//! Sending ledger commands to the Executor (E04.06). Included from `agent-hq-server.rs`.
//!
//! `send_once` is the only place that sends anything with an effect. It asks the Executor which
//! ledger it holds, takes the right to send in the database, and sends. After that the command is
//! only ever asked about (`resolve`), by its id.

use super::sessions_api::{
    err, find_native_reply, journal_failure, note_unverified_stop, registry_failure, ApiResult,
};
use super::{ipc_call, no_journal, AppState};
use agent_hq_backend::command_ledger::{
    absence_is_proof, ledger_mark, permission_decision, CommandKind, CommandOut, CommandState,
    STILL_PENDING,
};
use agent_hq_backend::events::now_ms;
use agent_hq_backend::redact;
use axum::{http::StatusCode, Json};
use serde_json::{json, Value};
use std::time::Duration;

/// How long the Executor gets to say it is there. Nothing has been sent at that point.
const PING_DEADLINE: Duration = Duration::from_secs(10);
/// How long another request for the same command waits for its result.
const JOIN_DEADLINE: Duration = Duration::from_secs(30);
/// A command still not sent after this has nobody sending it (longer than `PING_DEADLINE`).
const SENDER_GONE_MS: i64 = 12_000;
/// A command on its way gets this long to arrive before its id is closed.
const ARRIVAL_MS: i64 = 5_000;

pub(super) enum Sent {
    /// The Executor answered (possibly with an error).
    Answered(Value),
    /// It was sent and no answer came: the outcome is unknown. A timeout is not a failure.
    NoAnswer(String),
    /// Somebody else has, or had, the right to send it.
    NotMine,
    /// Certainly not sent; the Executor could not be reached.
    Unreachable(String),
    /// Not sent, but the database did not say whether the command is marked as sent.
    NotRecorded(ApiResult),
}

pub(super) async fn send_once(state: &AppState, command_id: &str, mut message: Value) -> Sent {
    let Some(journal) = state.journal.clone() else {
        return Sent::NotRecorded(no_journal());
    };
    let ping = json!({"protocol_version": 1, "type": "Ping"});
    let ledger = match tokio::time::timeout(PING_DEADLINE, ipc_call(state, ping)).await {
        Ok(Ok(answer)) => answer["ledger"].clone(),
        Ok(Err(m)) => return Sent::Unreachable(m),
        Err(_) => return Sent::Unreachable("executor did not answer".to_string()),
    };
    let reference = ledger["ref"].as_str().unwrap_or("");
    match journal.command_begin(command_id, &ledger).await {
        Ok(true) => {}
        Ok(false) => return Sent::NotMine,
        Err(e) => return Sent::NotRecorded(registry_failure(&e)),
    }
    message["protocol_version"] = json!(1);
    message["idempotency_key"] = json!(command_id);
    message["ledger_ref"] = json!(reference);
    match ipc_call(state, message).await {
        Ok(answer) => Sent::Answered(answer),
        Err(m) => Sent::NoAnswer(m),
    }
}

/// Store what is known about a command. If that cannot be stored now, a background task finds it
/// out again from the Executor ledger.
pub(super) async fn settle(
    state: &AppState,
    command_id: &str,
    to: CommandState,
    reason: &str,
    result: &Value,
    answer: &Value,
) {
    let Some(journal) = state.journal.clone() else {
        return;
    };
    let instance = answer["executor_instance_id"].as_str().unwrap_or("");
    if let Err(e) = journal
        .command_settle(command_id, to, reason, result, instance, "")
        .await
    {
        eprintln!("[agent-hq-server] result of {command_id} not stored: {e}");
        spawn_resolver(state.clone(), command_id.to_string());
    }
}

/// What the recorded or reported effect of an input / cancel command means for the command.
fn state_of(effect: &str) -> CommandState {
    match effect {
        "applied" => CommandState::Completed,
        "refused" => CommandState::Rejected,
        _ => CommandState::Uncertain,
    }
}

/// Settle an input / permission command from the Executor's answer; returns the new state.
pub(super) async fn settle_by_effect(
    state: &AppState,
    command_id: &str,
    result: &Value,
    answer: &Value,
) -> CommandState {
    let to = state_of(answer["effect"].as_str().unwrap_or(""));
    let reason = answer["error_code"].as_str().unwrap_or("");
    settle(state, command_id, to, reason, result, answer).await;
    to
}

/// Ask the Executor for its record of a command. With `close`, an id it has no record of is closed
/// for good, so that a delivery still on its way is refused.
async fn ask(state: &AppState, c: &CommandOut, close: bool) -> Result<Value, String> {
    let mut payload = json!({"idempotency_key": c.command_id, "ledger_mark": ledger_mark(c)});
    if close {
        payload["void_if_absent"] = json!(true);
    }
    ipc_call(
        state,
        json!({"protocol_version": 1, "type": "QueryState", "payload": payload}),
    )
    .await
}

/// Find out which execution a sent `execution.start` command led to. Never sends it.
pub(super) async fn find_execution(
    state: &AppState,
    command_id: &str,
) -> Result<CommandOut, ApiResult> {
    let journal = state.journal.clone().ok_or_else(no_journal)?;
    let t0 = std::time::Instant::now();
    let mut checked = false;
    loop {
        let c = journal
            .command(command_id)
            .await
            .map_err(journal_failure)?
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown command"))?;
        let uncertain = c.command_state() == CommandState::Uncertain;
        if !c.session_id.is_empty()
            || c.command_state().is_final()
            || (uncertain && checked)
            || t0.elapsed() > JOIN_DEADLINE
        {
            return Ok(c);
        }
        let late = (now_ms() as i64) - c.dispatched_ms > 1_500;
        if uncertain || late {
            checked = resolve_execution(state, &journal, &c).await == Ok(true);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn resolve_execution(
    state: &AppState,
    journal: &agent_hq_backend::journal::Journal,
    c: &CommandOut,
) -> Result<bool, String> {
    let mut answer = ask(state, c, false).await?;
    if answer["error_code"] == "NOT_FOUND" {
        if !absence_is_proof(c, &answer["ledger"]) {
            put(
                journal,
                c,
                CommandState::Uncertain,
                "LEDGER_NOT_COMPARABLE",
                &answer,
            )
            .await?;
            return Ok(true);
        }
        if (now_ms() as i64) - c.dispatched_ms < ARRIVAL_MS {
            return Ok(false);
        }
        answer = ask(state, c, true).await?;
        // The ledger may have been exchanged between the two questions.
        if answer["ok"] == true && !absence_is_proof(c, &answer["ledger"]) {
            let why = "LEDGER_NOT_COMPARABLE";
            put(journal, c, CommandState::Uncertain, why, &answer).await?;
            return Ok(true);
        }
    }
    if answer["ok"] != true {
        return Err(format!("executor query failed: {answer}"));
    }
    let execution = answer["session_id"].as_str().unwrap_or("");
    if answer["never_spawned"] == true {
        put(journal, c, CommandState::Rejected, "NOT_RECEIVED", &answer).await?;
    } else if !execution.is_empty() {
        let instance = answer["executor_instance_id"].as_str().unwrap_or("");
        journal
            .command_settle(
                &c.command_id,
                CommandState::Applied,
                "",
                &Value::Null,
                instance,
                execution,
            )
            .await?;
    } else if answer["in_progress"] == true {
        return Ok(false);
    } else {
        put(journal, c, CommandState::Uncertain, "INTERRUPTED", &answer).await?;
    }
    Ok(true)
}

/// Find out from the Executor what became of a permission / stop / input command. Never sends it.
/// `Ok(true)`: no better answer is to be expected.
pub(super) async fn resolve(state: &AppState, c: &CommandOut) -> Result<bool, String> {
    let journal = state.journal.clone().ok_or("journal unavailable")?;
    let was = c.command_state();
    if was.is_final() {
        return Ok(true);
    }
    if was == CommandState::Accepted {
        // Whoever stored it is gone. It was not sent, and it is not sent now without its user.
        // `false`: somebody did send it a moment ago.
        return Ok(journal.command_withdraw(&c.command_id).await?);
    }
    // A stop of what an earlier Executor left (E04.09) is about processes, not about the attempt.
    let leftovers = c.command_type == "session.stop" && c.target == "leftovers";
    if leftovers && was == CommandState::Uncertain {
        return Ok(true);
    }
    let mut answer = ask(state, c, false).await?;
    if answer["error_code"] == "NOT_FOUND" {
        if !absence_is_proof(c, &answer["ledger"]) {
            put(
                &journal,
                c,
                CommandState::Uncertain,
                "LEDGER_NOT_COMPARABLE",
                &answer,
            )
            .await?;
            return Ok(true);
        }
        if (now_ms() as i64) - c.dispatched_ms < ARRIVAL_MS {
            return Ok(false);
        }
        answer = ask(state, c, true).await?;
        // The ledger may have been exchanged between the two questions.
        if answer["ok"] == true && !absence_is_proof(c, &answer["ledger"]) {
            let why = "LEDGER_NOT_COMPARABLE";
            put(&journal, c, CommandState::Uncertain, why, &answer).await?;
            return Ok(true);
        }
    }
    if answer["ok"] != true {
        return Err(format!("executor query failed: {answer}"));
    }
    if answer["never_spawned"] == true {
        put(&journal, c, CommandState::Rejected, "NOT_RECEIVED", &answer).await?;
        return Ok(true);
    }
    let Some(outcome) = answer["outcome"].as_str() else {
        if answer["in_progress"] == true {
            put(&journal, c, CommandState::Acknowledged, "", &answer).await?;
            return Ok(false);
        }
        // The Executor stopped while it was carrying the command out.
        put(&journal, c, CommandState::Uncertain, "INTERRUPTED", &answer).await?;
        return Ok(true);
    };
    let (effect, detail) = outcome.split_once(':').unwrap_or((outcome, ""));
    let mut to = state_of(effect);
    let mut reason = if effect == "applied" { "" } else { detail };
    if leftovers && effect == "applied" {
        (to, reason) = (CommandState::Uncertain, "OUTCOME_NOT_CONFIRMED");
    } else if c.command_type == "session.stop" && effect == "applied" && detail != "CANCELLED" {
        note_unverified_stop(&journal, c).await;
        (to, reason) = (CommandState::Uncertain, "STOP_NOT_VERIFIED");
    }
    if c.command_type == "session.permission" && to == CommandState::Uncertain {
        if let Some((better, why)) = find_native_reply(state, &journal, c).await {
            (to, reason) = (better, why);
        }
    }
    put(&journal, c, to, reason, &answer).await?;
    Ok(true)
}

async fn put(
    journal: &agent_hq_backend::journal::Journal,
    c: &CommandOut,
    to: CommandState,
    reason: &str,
    answer: &Value,
) -> Result<(), String> {
    let instance = answer["executor_instance_id"].as_str().unwrap_or("");
    journal
        .command_settle(&c.command_id, to, reason, &Value::Null, instance, "")
        .await?;
    Ok(())
}

/// The result of a command another request is carrying out, or that was left without one.
pub(super) async fn joined(state: &AppState, command_id: &str) -> Result<CommandOut, ApiResult> {
    let journal = state.journal.clone().ok_or_else(no_journal)?;
    let t0 = std::time::Instant::now();
    let mut asked = 0;
    loop {
        let c = journal
            .command(command_id)
            .await
            .map_err(journal_failure)?
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown command"))?;
        let open = !c.command_state().is_final();
        let uncertain = c.command_state() == CommandState::Uncertain;
        if !open || (uncertain && asked > 0) || t0.elapsed() > JOIN_DEADLINE {
            return Ok(c);
        }
        // The request that sent it normally records the result itself; look only when that takes
        // longer than usual, or when there is nobody left to do it.
        // One that is not sent yet is left to its sender for as long as that may still be trying.
        let sending = c.command_state() == CommandState::Accepted
            && (now_ms() as i64) - c.created_ms < SENDER_GONE_MS;
        if uncertain || (!sending && t0.elapsed().as_millis() > 1500 * (asked + 1)) {
            asked += 1;
            let _ = resolve(state, &c).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Look a command up in the background until there is an answer: with growing pauses, and not
/// forever. Whoever asks for the command later looks again.
pub(super) fn spawn_resolver(state: AppState, command_id: String) {
    tokio::spawn(async move {
        let mut pause = Duration::from_secs(1);
        for _ in 0..RESOLVE_ROUNDS {
            let Some(journal) = state.journal.clone() else {
                return;
            };
            match journal.command(&command_id).await {
                Ok(None) => return,
                Ok(Some(c)) => {
                    if resolve(&state, &c).await == Ok(true) {
                        return;
                    }
                }
                Err(_) => {}
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(Duration::from_secs(60));
        }
        eprintln!("[agent-hq-server] {command_id} still open; looked up again on request");
    });
}

/// About half an hour.
const RESOLVE_ROUNDS: u32 = 35;

/// Control Plane restart: permission and stop commands without a result are looked up, never sent.
pub(super) async fn resolve_open_commands_on_start(state: &AppState) {
    let Some(journal) = state.journal.clone() else {
        return;
    };
    match journal.unsettled_side_commands().await {
        Ok(open) => {
            for c in open {
                eprintln!(
                    "[agent-hq-server] looking up open command {} state={}",
                    c.command_id, c.state
                );
                spawn_resolver(state.clone(), c.command_id);
            }
        }
        Err(e) => eprintln!("[agent-hq-server] open-command scan failed: {e}"),
    }
}

pub(super) fn command_view(c: &CommandOut) -> Value {
    let known = |s: &str| if s.is_empty() { Value::Null } else { json!(s) };
    let time = |t: i64| if t > 0 { json!(t) } else { Value::Null };
    let mut result = c.result();
    redact::value(&mut result);
    json!({
        "command_id": c.command_id,
        "type": c.command_type,
        "request_id": known(&c.request_id),
        "owner": c.principal,
        "session_id": known(&c.hq_session_id),
        "attempt_id": known(&c.attempt_id),
        "workspace_id": known(&c.workspace_id),
        "target": known(&c.target),
        // Terminal input can be short enough to be guessed from its fingerprint.
        "payload_digest": (c.command_type != CommandKind::ExecutionInput.as_str())
            .then_some(&c.payload_hash),
        "state": c.state,
        "final": c.command_state().is_final(),
        "reason": known(&c.reason),
        "decision": permission_decision(c),
        "result": result,
        "send_count": c.send_count,
        "executor_session_id": known(&c.session_id),
        "executor_instance_id": known(&c.executor_instance_id),
        "ledger_ref": known(&c.ledger_ref),
        "created_ms": time(c.created_ms),
        "dispatched_ms": time(c.dispatched_ms),
        "updated_ms": time(c.updated_ms),
    })
}

/// An answer about a command that did not (provably) take effect.
pub(super) fn command_problem(c: &CommandOut) -> ApiResult {
    let (status, code, message) = match c.command_state() {
        CommandState::Rejected => (
            if c.reason == "NOT_FOUND" {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_GATEWAY
            },
            c.reason.as_str(),
            "the command had no effect",
        ),
        CommandState::Uncertain if c.reason == STILL_PENDING => (
            StatusCode::BAD_GATEWAY,
            STILL_PENDING,
            "the decision did not arrive as far as known: the runtime still asks; it is not repeated by itself",
        ),
        _ => (
            StatusCode::BAD_GATEWAY,
            "COMMAND_UNCERTAIN",
            "it cannot be confirmed whether the command took effect; it is not sent again",
        ),
    };
    (
        status,
        Json(json!({"error": message, "error_code": code, "command": command_view(c)})),
    )
}

/// Finish a command even when the browser that asked for it goes away.
pub(super) async fn detached(
    work: impl std::future::Future<Output = ApiResult> + Send + 'static,
) -> ApiResult {
    tokio::spawn(work).await.unwrap_or_else(|e| {
        eprintln!("[agent-hq-server] command task ended abnormally: {e}");
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL",
            "the request ended abnormally; look the command up before repeating it",
        )
    })
}
