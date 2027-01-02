//! Checkpoints (E04.08) and recovery (E04.09): when a checkpoint is written, how the workspace is
//! compared, and the two routes `GET /sessions/{sid}/continuity` and `POST /sessions/{sid}/recovery`.
//! Included by the Control Plane binary.
//!
//! Nothing here keeps a truth of its own: everything is read from the registry, the command ledger,
//! the Executor's last answer and the workspace itself, which is only ever read.

use super::sessions_api::Route;
use super::sessions_api::{self, ApiResult};
use super::AppState;
use agent_hq_backend::checkpoint::{sha, Audit, Checkpoint, Snapshot};
use agent_hq_backend::command_ledger::{
    command_digest, CommandKind, CommandState, NewCommand, Opened,
};
use agent_hq_backend::journal::Journal;
use agent_hq_backend::quota::{self, Limit};
use agent_hq_backend::recovery::{self, Facts};
use agent_hq_backend::redact;
use agent_hq_backend::session_state::AttemptPhase;
use agent_hq_backend::session_store::{AttemptOut, SessionRows};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Json;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

const LISTED: usize = 50;

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// The code of a disturbance that still holds.
fn disturbance(a: &AttemptOut) -> String {
    let d = parsed(&a.disturbance_json);
    match d["code"].as_str() {
        Some(code) if d["cleared_ms"].is_null() => code.to_string(),
        _ => String::new(),
    }
}

// --------------------------------------------------------------------------- the workspace

/// `{path: [size, sha256]}` of the workspace now, and whether that is all of it. `None`: it cannot be
/// read.
async fn survey(state: &AppState, workspace_id: &str) -> Option<(Map<String, Value>, bool)> {
    let dir = sessions_api::workspace_dir_of(state, workspace_id).await?;
    if !dir.is_dir() {
        return None;
    }
    let (files, truncated) =
        tokio::task::spawn_blocking(move || sessions_api::workspace_manifest(&dir))
            .await
            .ok()?;
    let map = files
        .into_iter()
        .map(|(path, (size, hash))| (path, json!([size, hash])))
        .collect();
    Some((map, truncated))
}

/// What changed between a checkpoint and now, and who did it as far as the evidence of the agent
/// executions says. A change made while an execution was running cannot be told apart.
async fn compare(
    journal: &Journal,
    workspace_id: &str,
    since_ms: i64,
    before: Option<&Snapshot>,
    now: Option<&(Map<String, Value>, bool)>,
) -> Result<Value, String> {
    let said = |status: &str, changes: Vec<Value>| {
        let count = changes.len();
        json!({
            "status": status,
            "changed_count": count,
            "changes": changes.into_iter().take(LISTED).collect::<Vec<_>>(),
            "needs_review": status == "external",
        })
    };
    let Some((now, truncated)) = now else {
        return Ok(said("unavailable", Vec::new()));
    };
    let Some(before) = before else {
        return Ok(said("undetermined", Vec::new()));
    };
    let old: Map<String, Value> = serde_json::from_str(&before.files_json).unwrap_or_default();
    let mut changed: Vec<(&String, &str)> = Vec::new();
    for (path, value) in now {
        match old.get(path) {
            None => changed.push((path, "added")),
            Some(was) if was != value => changed.push((path, "modified")),
            Some(_) => {}
        }
    }
    changed.extend(
        old.keys()
            .filter(|p| !now.contains_key(*p))
            .map(|p| (p, "removed")),
    );
    if changed.is_empty() {
        // A survey that was cut off cannot say that nothing changed.
        // Neither can one that did not read the large files.
        let unread = now.values().any(|v| v[1] == "not-hashed-large");
        let status = if *truncated || before.truncated || unread {
            "undetermined"
        } else {
            "unchanged"
        };
        return Ok(said(status, Vec::new()));
    }
    let attempts = journal
        .attempts_in_workspace(workspace_id, since_ms)
        .await
        .map_err(|e| e.to_string())?;
    let running = attempts
        .iter()
        .any(|a| !a.attempt_phase().is_ended() && a.attempt_phase() != AttemptPhase::Queued);
    let evidence: Vec<Value> = attempts.iter().map(|a| parsed(&a.evidence_json)).collect();
    let by_agent = |path: &str, change: &str| {
        evidence.iter().any(|e| {
            if change == "removed" {
                return e["removed"]
                    .as_array()
                    .is_some_and(|all| all.iter().any(|p| p == path));
            }
            ["added", "modified"].iter().any(|kind| {
                e[kind].as_array().is_some_and(|all| {
                    all.iter()
                        .any(|f| f["path"] == path && f["sha256"] == now[path][1])
                })
            })
        })
    };
    // An execution that ended without evidence (cut off) leaves open what it changed.
    let unrecorded = attempts.iter().any(|a| {
        a.attempt_phase().is_ended()
            && !a.executor_session_id.is_empty()
            && a.evidence_json.is_empty()
    });
    let changes: Vec<Value> = changed
        .iter()
        .map(|(path, change)| {
            let by = match (running, by_agent(path, change)) {
                (true, _) => "unknown",
                (false, true) => "agent",
                (false, false) if unrecorded => "unknown",
                (false, false) => "external",
            };
            json!({"path": path, "change": change, "by": by})
        })
        .collect();
    let unknown = changes.iter().any(|c| c["by"] == "unknown");
    let status = if running || *truncated || before.truncated || unknown {
        "undetermined"
    } else if changes.iter().any(|c| c["by"] == "external") {
        "external"
    } else {
        "agent"
    };
    let mut out = said(status, changes);
    // While something runs the answer comes later; what nobody recorded needs a person.
    if !running && unrecorded && unknown {
        out["needs_review"] = json!(true);
    }
    Ok(out)
}

// --------------------------------------------------------------------------- writing one

fn changed_files(evidence: &str) -> Vec<Value> {
    let e = parsed(evidence);
    let mut out: Vec<Value> = Vec::new();
    for kind in ["added", "modified"] {
        let found = e[kind].as_array().into_iter().flatten();
        out.extend(found.map(|f| f["path"].clone()));
    }
    out.extend(e["removed"].as_array().into_iter().flatten().cloned());
    out.truncate(LISTED);
    out
}

/// One checkpoint of a session at a time, so two writers cannot describe it out of order.
fn turn(sid: &str) -> Arc<tokio::sync::Mutex<()>> {
    static TURNS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let turns = TURNS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut all = turns.lock().expect("checkpoint turns poisoned");
    all.entry(sid.to_string()).or_default().clone()
}

/// Write down where the work stands. A failure is told and does not stop what the caller does.
pub(super) async fn take(state: &AppState, sid: &str, reason: &str) {
    if let Err(e) = try_take(state, sid, Some(reason), None).await {
        eprintln!("[agent-hq-server] checkpoint of {sid} ({reason}) not written: {e}");
    }
}

/// The workspace is not the one the person looked at.
const MOVED: &str = "the workspace changed since it was looked at";

async fn try_take(
    state: &AppState,
    sid: &str,
    // `None`: say why from what is read here, the same rows the content is made of.
    reason: Option<&str>,
    expected: Option<&str>,
) -> Result<(), String> {
    let Some(journal) = state.journal.clone() else {
        return Ok(());
    };
    let gate = turn(sid);
    let _turn = gate.lock().await;
    let text = |e: &dyn std::fmt::Display| e.to_string();
    let Some(rows) = journal.load_view(sid).await.map_err(|e| text(&e))? else {
        return Ok(());
    };
    let (s, Some(last)) = (&rows.session, rows.attempts.last()) else {
        return Ok(());
    };
    let work = parsed(&s.work_context_json);
    let surveyed = survey(state, &s.workspace_id).await;
    let snapshot = surveyed.as_ref().map(|(files, truncated)| {
        let files_json = Value::Object(files.clone()).to_string();
        Snapshot {
            digest: Snapshot::content_digest(&files_json, *truncated),
            files_json,
            truncated: *truncated,
        }
    });
    if expected.is_some_and(|d| snapshot.as_ref().is_none_or(|s| s.digest != d)) {
        return Err(MOVED.to_string());
    }
    let previous = journal.checkpoints(sid).await.map_err(|e| text(&e))?;
    let since_previous = match previous.iter().find(|c| c.is_intact()) {
        None => Value::Null,
        Some(c) => {
            let before = journal
                .snapshot(&c.snapshot_digest)
                .await
                .map_err(|e| text(&e))?;
            compare(
                &journal,
                &s.workspace_id,
                c.created_ms,
                before.as_ref(),
                surveyed.as_ref(),
            )
            .await?
        }
    };
    let attempts: Vec<Value> = rows
        .attempts
        .iter()
        .rev()
        .take(20)
        .rev()
        .map(|a| {
            json!({
                "attempt_no": a.attempt_no,
                "instruction": clip(&a.prompt, 500),
                "phase": a.phase,
                "evidence_recorded": !a.evidence_json.is_empty(),
                "changed_files": changed_files(&a.evidence_json),
            })
        })
        .collect();
    let pending: Vec<Value> = rows
        .attention
        .iter()
        .filter(|i| agent_hq_backend::attention::is_active(&i.state))
        .map(|i| {
            json!({"id": i.attention_id, "kind": i.kind, "state": i.state,
                   "reason": i.reason, "native_request_id": i.native_request_id})
        })
        .collect();
    let reason = reason.unwrap_or(match last.attempt_phase() {
        AttemptPhase::Completed => "instruction_completed",
        AttemptPhase::Failed => "execution_failed",
        AttemptPhase::Cancelled => "execution_stopped",
        AttemptPhase::Unknown | AttemptPhase::CancelUnverified => "runtime_disturbed",
        _ if !disturbance(last).is_empty() => "runtime_disturbed",
        _ if !pending.is_empty() => "attention_requested",
        _ => "context_changed",
    });
    let command = rows.commands.last().map_or(
        Value::Null,
        |c| json!({"command_id": c.command_id, "type": c.command_type, "state": c.state}),
    );
    let body = json!({
        "objective": work["objective"],
        "scope": work["scope"],
        "acceptance": work["acceptance"],
        "task_revision": work["task_revision"],
        "last_instruction": clip(&last.prompt, 2000),
        "done": attempts,
        // No source reports what is left to do, so none is written.
        "remaining": Value::Null,
        "pending_attention": pending,
        "last_command": command,
        "evidence_attempt_id": (!last.evidence_json.is_empty()).then(|| last.attempt_id.clone()),
        "disturbance": disturbance(last),
    });
    let digest_of = snapshot.as_ref().map_or("", |s| s.digest.as_str());
    // A review is worth recording also when nothing else moved since.
    let reviewed = if reason == "workspace_reviewed" {
        agent_hq_backend::events::now_ms().to_string()
    } else {
        String::new()
    };
    let material_digest = sha(&[
        &reviewed,
        &body.to_string(),
        &last.attempt_id,
        &last.phase,
        &s.native_session_id,
        &last.executor_instance_id,
        digest_of,
    ]);
    let mut body = body;
    body["workspace_since_previous"] = since_previous;
    let item = Checkpoint {
        hq_session_id: sid.to_string(),
        attempt_id: last.attempt_id.clone(),
        attempt_no: last.attempt_no,
        native_session_id: s.native_session_id.clone(),
        profile_principal: s.profile_principal.clone(),
        profile_revision: s.profile_revision,
        executor_instance_id: last.executor_instance_id.clone(),
        workspace_id: s.workspace_id.clone(),
        workspace_name: s.workspace_name.clone(),
        reason: reason.to_string(),
        phase: last.phase.clone(),
        body_json: body.to_string(),
        snapshot_digest: digest_of.to_string(),
        event_seq: last.last_seq,
        material_digest,
        ..Default::default()
    };
    journal
        .add_checkpoint(&item, snapshot.as_ref())
        .await
        .map_err(|e| text(&e))?;
    Ok(())
}

/// Called after every look at an execution. Writes a checkpoint only when something that matters
/// changed: the phase, what waits for a human, a disturbance, or who runs it. Output never does.
pub(super) async fn observe(state: &AppState, sid: &str) {
    static SEEN: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    let Some(journal) = state.journal.clone() else {
        return;
    };
    let Ok(Some(rows)) = journal.load_view(sid).await else {
        return;
    };
    let Some(last) = rows.attempts.last() else {
        return;
    };
    let waiting: Vec<&str> = rows
        .attention
        .iter()
        .filter(|i| agent_hq_backend::attention::is_active(&i.state))
        .map(|i| i.attention_id.as_str())
        .collect();
    let disturbed = disturbance(last);
    let key = format!(
        "{} {} {disturbed} {} {} {}",
        last.attempt_id,
        last.phase,
        waiting.join(","),
        last.executor_instance_id,
        rows.session.native_session_id,
    );
    if seen.lock().expect("seen poisoned").get(sid) == Some(&key) {
        return;
    }
    match try_take(state, sid, None, None).await {
        Ok(()) => {
            let mut all = seen.lock().expect("seen poisoned");
            all.insert(sid.to_string(), key);
        }
        Err(e) => eprintln!("[agent-hq-server] checkpoint of {sid} not written: {e}"),
    }
}

/// The Control Plane is stopping: write down where every open execution stands.
pub(super) async fn take_all_open(state: &AppState) {
    let Some(journal) = state.journal.clone() else {
        return;
    };
    for a in journal.list_open_attempts().await.unwrap_or_default() {
        take(state, &a.sid, "shutdown").await;
    }
}

// --------------------------------------------------------------------------- reading

/// Everything recovery decides on, read now.
/// What is known about the provider of this session (E04.10). Nothing observed is said as that.
/// What is left of a subscription is never stated: the runtime does not tell it. E05: what the
/// provider said about the instruction of another account is theirs; that a shared key is refused,
/// and until when, is everybody's who uses it.
fn provider_view(
    limits: &[Limit],
    session_model: &str,
    asked: Option<&Route>,
    principal: &str,
) -> Vec<Value> {
    let now = agent_hq_backend::events::now_ms() as i64;
    // One per model: what holds, else what was seen last.
    let mut by_model: std::collections::BTreeMap<&str, &Limit> = Default::default();
    let defaults = Route::defaults_of(asked, limits);
    for l in limits.iter().filter(|l| {
        l.applies(session_model, &defaults)
            && match asked {
                Some(r) => l.covers(Some(&r.source(l.provider()))),
                // Not known what this folder uses: its own, and what concerns the shared login.
                None => l.concerns(principal),
            }
    }) {
        let kept = by_model.entry(&l.model).or_insert(l);
        if (l.holds(now), l.observed_ms) > (kept.holds(now), kept.observed_ms) {
            *kept = l;
        }
    }
    let mut all: Vec<Value> = by_model
        .into_values()
        .map(|l| {
            let own = l.principal == principal;
            json!({
                "model": (!l.model.is_empty()).then_some(&l.model),
                "status": l.status,
                "reason": (own && !l.reason.is_empty()).then_some(&l.reason),
                "error_type": (own && !l.error_type.is_empty()).then_some(&l.error_type),
                "observed_ms": own.then_some(l.observed_ms),
                "retry_at_ms": (l.retry_at_ms > now).then_some(l.retry_at_ms),
                "retry_source": (l.retry_at_ms > now).then_some(&l.retry_source),
                "holds": l.holds(now),
                "fresh": l.is_fresh(now),
                "remaining": "unsupported",
            })
        })
        .collect();
    if all.is_empty() {
        all.push(json!({
            "model": (!session_model.is_empty()).then_some(session_model),
            "status": quota::UNKNOWN, "reason": null, "error_type": null, "observed_ms": null,
            "retry_at_ms": null, "retry_source": null, "holds": false, "fresh": false,
            "remaining": "unsupported",
        }));
    }
    all
}

struct Look {
    limits: Vec<Limit>,
    /// The configuration in force here; only asked while something is known about a provider.
    route: Option<Route>,
    /// What the Executor last said its runtime is; null = it has not.
    runtime: Value,
    rows: SessionRows,
    facts: Facts<'static>,
    latest: Option<Checkpoint>,
    history: Vec<Value>,
    workspace: Value,
    disturbed: String,
}

/// The runtime said that it does not have the session that was to be resumed.
fn native_lost(a: &AttemptOut) -> bool {
    a.attempt_phase() == AttemptPhase::Failed
        && [&a.output, &a.exit_json, &a.report_json]
            .iter()
            .any(|t| t.contains("native session") && t.contains("not found"))
}

async fn look(state: &AppState, sid: &str) -> Result<Look, ApiResult> {
    let journal = sessions_api::journal_of(state)?.clone();
    let rows = journal
        .load_view(sid)
        .await
        .map_err(sessions_api::journal_failure)?
        .ok_or_else(|| sessions_api::err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown session"))?;
    let all = journal
        .checkpoints(sid)
        .await
        .map_err(sessions_api::journal_failure)?;
    let limits = journal
        .limits()
        .await
        .map_err(sessions_api::journal_failure)?;
    let history = all
        .iter()
        .take(10)
        .map(|c| {
            json!({"revision": c.revision, "reason": c.reason, "created_ms": c.created_ms,
                   "attempt_no": c.attempt_no, "phase": c.phase, "valid": c.is_intact()})
        })
        .collect();
    let latest = all.iter().find(|c| c.is_intact()).cloned();
    let checkpoint = match all.first() {
        None => recovery::Checkpoint::None,
        Some(c) if c.is_intact() => recovery::Checkpoint::Valid,
        Some(_) => recovery::Checkpoint::LatestInvalid {
            older_valid: latest.is_some(),
        },
    };
    let mut workspace = match &latest {
        None => Value::Null,
        Some(c) => {
            let before = journal
                .snapshot(&c.snapshot_digest)
                .await
                .map_err(sessions_api::journal_failure)?;
            let now = survey(state, &rows.session.workspace_id).await;
            let digest = now.as_ref().map(|(files, truncated)| {
                Snapshot::content_digest(&Value::Object(files.clone()).to_string(), *truncated)
            });
            let mut found = compare(
                &journal,
                &rows.session.workspace_id,
                c.created_ms,
                before.as_ref(),
                now.as_ref(),
            )
            .await
            .map_err(|why| {
                sessions_api::err(StatusCode::SERVICE_UNAVAILABLE, "JOURNAL_UNAVAILABLE", &why)
            })?;
            found["digest"] = json!(digest);
            found
        }
    };
    // An outside change that a later checkpoint already took in stays unreviewed until somebody
    // has looked: the newest of "found one" and "reviewed" decides.
    let absorbed = all
        .iter()
        .filter(|c| c.is_intact())
        .find_map(|c| {
            if c.reason == "workspace_reviewed" {
                return Some(None);
            }
            let found = parsed(&c.body_json)["workspace_since_previous"].clone();
            (found["needs_review"] == true).then_some(Some(found))
        })
        .flatten();
    // Until then it is what the person is shown, not "unchanged since" the checkpoint that has it.
    if let Some(found) = &absorbed {
        if !workspace.is_null() && workspace["needs_review"] != true {
            for key in ["status", "changed_count", "changes", "needs_review"] {
                workspace[key] = found[key].clone();
            }
        }
    }
    let seen = super::executor_seen(state);
    let last = rows.attempts.last();
    let disturbed = last.map(disturbance).unwrap_or_default();
    let replaced = last.is_some_and(|a| {
        !a.executor_instance_id.is_empty()
            && !seen.instance_id.is_empty()
            && a.executor_instance_id != seen.instance_id
    });
    let leftovers = last.filter(|_| replaced).map_or(0, |a| {
        let observed = sessions_api::observed_of(&a.attempt_id);
        observed["survivors"].as_array().map_or(0, Vec::len)
    });
    let facts = Facts {
        phase: last.map(AttemptOut::attempt_phase),
        link: seen.link,
        replaced,
        leftovers,
        // Filled in by `Look::facts`, which can borrow it.
        disturbance: "",
        command_uncertain: last.is_some_and(|a| {
            rows.commands.iter().any(|c| {
                c.attempt_id == a.attempt_id
                    && c.target != "leftovers"
                    && matches!(
                        c.command_state(),
                        CommandState::Uncertain | CommandState::Dispatched
                    )
            })
        }),
        bound_to_runtime: last.is_some_and(|a| !a.executor_session_id.is_empty()),
        native_known: !rows.session.native_session_id.is_empty(),
        native_unavailable: last.is_some_and(native_lost),
        rebooted: last.is_some_and(|a| a.exit_json.contains("HOST_REBOOTED")),
        permission_unverified: rows
            .attention
            .iter()
            .any(|i| i.state == agent_hq_backend::attention::UNVERIFIED),
        checkpoint,
        workspace_held: last.is_some_and(|a| {
            rows.writers
                .iter()
                .any(|w| w.attempt_id == a.attempt_id && w.state == "HELD")
        }),
        slot_free: last.is_none_or(|a| sessions_api::slot_free(&a.attempt_id)),
        blocked: rows.claim.is_some()
            || rows
                .attempts
                .iter()
                .any(|a| a.attempt_phase().is_unresolved()),
        workspace_needs_review: workspace["needs_review"] == true || absorbed.is_some(),
    };
    // Asked only where something is known about a provider.
    let route = match limits.is_empty() {
        false => sessions_api::route_of(state, &journal, &rows.session.workspace_id).await,
        true => None,
    };
    Ok(Look {
        limits,
        route,
        runtime: super::executor_seen(state).runtime,
        rows,
        facts,
        latest,
        history,
        workspace,
        disturbed,
    })
}

impl Look {
    fn facts(&self) -> Facts<'_> {
        Facts {
            disturbance: &self.disturbed,
            ..self.facts.clone()
        }
    }

    fn view(&self, audit: &[Audit]) -> Value {
        let facts = self.facts();
        let (mode, note) = recovery::continuity(&facts);
        let conditions: Vec<Value> = recovery::conditions(&facts)
            .iter()
            .map(|c| {
                json!({"code": c.code, "reason": c.reason, "evidence": c.evidence,
                       "impact": c.impact})
            })
            .collect();
        let checkpoint = self.latest.as_ref().map_or(Value::Null, |c| {
            json!({
                "id": c.checkpoint_id,
                "revision": c.revision,
                "reason": c.reason,
                "created_ms": c.created_ms,
                "attempt_id": c.attempt_id,
                "attempt_no": c.attempt_no,
                "phase": c.phase,
                "native_session_id": c.native_session_id,
                "executor_instance_id": c.executor_instance_id,
                "workspace_id": c.workspace_id,
                "workspace_name": c.workspace_name,
                "agent_profile": {"principal": c.profile_principal, "revision": c.profile_revision},
                "event_seq": c.event_seq,
                "context": parsed(&c.body_json),
            })
        });
        let last = self.rows.attempts.last();
        let provider = provider_view(
            &self.limits,
            &self.rows.session.model,
            self.route.as_ref(),
            &self.rows.session.owner_principal,
        );
        json!({
            "provider": provider,
            "runtime": self.runtime,
            "session_id": self.rows.session.sid,
            "attempt_id": last.map(|a| a.attempt_id.clone()),
            "phase": last.map(|a| a.phase.clone()),
            "checkpoint": checkpoint,
            "history": self.history,
            "workspace": self.workspace,
            "continuity": {"mode": mode, "note": note},
            "conditions": conditions,
            "actions": recovery::actions(&facts),
            "audit": audit.iter().map(|a| json!({"action": a.action, "by": a.principal,
                "at_ms": a.at_ms, "attempt_id": a.attempt_id,
                "outcome": parsed(&a.outcome_json)})).collect::<Vec<_>>(),
        })
    }
}

async fn owned(
    state: &AppState,
    headers: &HeaderMap,
    sid: &str,
    mutating: bool,
) -> Result<String, ApiResult> {
    let principal = sessions_api::authenticate(state, headers, mutating).await?;
    sessions_api::load_owned_session(state, &principal, sid).await?;
    Ok(principal)
}

async fn answer(state: &AppState, sid: &str) -> Result<ApiResult, ApiResult> {
    let look = look(state, sid).await?;
    let journal = sessions_api::journal_of(state)?;
    let audit = journal
        .audits(sid)
        .await
        .map_err(sessions_api::journal_failure)?;
    // It quotes a provider and the runtime: cleaned as every other answer (E05 batch 5.4).
    let mut view = look.view(&audit);
    redact::value(&mut view);
    Ok((StatusCode::OK, Json(view)))
}

pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> ApiResult {
    let done = async {
        owned(&state, &headers, &sid, false).await?;
        answer(&state, &sid).await
    };
    done.await.unwrap_or_else(|e| e)
}

#[derive(Debug, Deserialize)]
pub struct Act {
    action: String,
    /// The attempt and the phase the person saw: an action on anything else is refused.
    attempt_id: String,
    phase: String,
    /// The `workspace.digest` that was on the screen; a review needs it.
    #[serde(default)]
    seen: Option<String>,
}

pub async fn act(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
    Json(req): Json<Act>,
) -> ApiResult {
    super::commands_api::detached(act_now(state, headers, sid, req)).await
}

async fn act_now(state: AppState, headers: HeaderMap, sid: String, req: Act) -> ApiResult {
    let done = async {
        let principal = owned(&state, &headers, &sid, true).await?;
        let seen = look(&state, &sid).await?;
        let Some(last) = seen.rows.attempts.last().cloned() else {
            return Err(sessions_api::err(
                StatusCode::CONFLICT,
                "NO_ATTEMPT",
                "session has no attempt",
            ));
        };
        if last.attempt_id != req.attempt_id || last.phase != req.phase {
            return Err(sessions_api::err(
                StatusCode::CONFLICT,
                "STALE_COMMAND",
                "the session changed since this was shown; look again",
            ));
        }
        if !recovery::actions(&seen.facts()).contains(&req.action.as_str()) {
            return Err(sessions_api::err(
                StatusCode::CONFLICT,
                "ACTION_NOT_AVAILABLE",
                "this cannot be done now",
            ));
        }
        // A review is itself the checkpoint of what was looked at.
        if req.action != "review_workspace" {
            take(&state, &sid, "before_recovery").await;
        }
        let outcome = match req.action.as_str() {
            "check_again" => check_again(&state, &sid, &last).await,
            "stop_leftovers" => stop_leftovers(&state, &principal, &seen, &last).await?,
            "review_workspace" => {
                let looked = req.seen.as_deref().unwrap_or("");
                try_take(&state, &sid, Some("workspace_reviewed"), Some(looked))
                    .await
                    .map_err(|why| {
                        let (status, code) = if why == MOVED {
                            (StatusCode::CONFLICT, "STALE_COMMAND")
                        } else {
                            (StatusCode::SERVICE_UNAVAILABLE, "JOURNAL_UNAVAILABLE")
                        };
                        sessions_api::err(status, code, &why)
                    })?;
                json!({"reviewed": true})
            }
            "start_from_checkpoint" => start_from(&state, &headers, &principal, &seen).await?,
            // `stop` and `send_follow_up` have their own routes, which the ledger already covers.
            _ => {
                return Err(sessions_api::err(
                    StatusCode::BAD_REQUEST,
                    "INVALID_ACTION",
                    "use the stop or message route for this",
                ))
            }
        };
        let journal = sessions_api::journal_of(&state)?;
        let at_ms = agent_hq_backend::events::now_ms() as i64;
        let audit = Audit {
            audit_id: format!("aud-{}", super::random_hex(10)),
            hq_session_id: sid.clone(),
            attempt_id: last.attempt_id.clone(),
            action: req.action.clone(),
            principal,
            at_ms,
            outcome_json: outcome.to_string(),
        };
        if let Err(e) = journal.add_audit(&audit).await {
            eprintln!("[agent-hq-server] {sid}: recovery not recorded in the audit: {e}");
        }
        let (status, Json(mut view)) = answer(&state, &sid).await?;
        let mut outcome = outcome;
        agent_hq_backend::redact::value(&mut outcome);
        view["outcome"] = outcome;
        Ok((status, Json(view)))
    };
    done.await.unwrap_or_else(|e| e)
}

/// Ask again. Reads from the Executor and records what it says; sends no instruction.
async fn check_again(state: &AppState, sid: &str, last: &AttemptOut) -> Value {
    let looked = sessions_api::reconcile_attempt(state, sid, last.attempt_no).await;
    if let Some(journal) = &state.journal {
        for c in journal.session_commands(sid).await.unwrap_or_default() {
            if c.command_state() == CommandState::Uncertain {
                super::commands_api::spawn_resolver(state.clone(), c.command_id);
            }
        }
    }
    match looked {
        Ok(_) => json!({"asked": true}),
        Err(why) => json!({"asked": false, "why": why}),
    }
}

/// End what an earlier Executor left running, once per press, recorded in the command ledger.
async fn stop_leftovers(
    state: &AppState,
    principal: &str,
    seen: &Look,
    last: &AttemptOut,
) -> Result<Value, ApiResult> {
    let journal = sessions_api::journal_of(state)?;
    let digest = command_digest(CommandKind::SessionStop, &[&last.attempt_id, "leftovers"]);
    let command = NewCommand {
        command_id: &format!("hq-{}-leftovers", last.attempt_id),
        kind: CommandKind::SessionStop,
        principal,
        request_id: "",
        hq_session_id: &seen.rows.session.sid,
        attempt_id: &last.attempt_id,
        workspace_id: &seen.rows.session.workspace_id,
        target: "leftovers",
        seq: 1,
        digest: &digest,
    };
    let c = match journal.open_command(&command, true).await {
        Ok(Opened::New(c)) => c,
        Ok(_) => {
            return Err(sessions_api::err(
                StatusCode::CONFLICT,
                "STOP_IN_PROGRESS",
                "this is being done already",
            ))
        }
        Err(e) => return Err(sessions_api::registry_failure(&e)),
    };
    let message = json!({
        "type": "CancelRequest",
        "session_id": last.executor_session_id,
        "payload": {"leftovers": true},
    });
    use super::commands_api::{send_once, settle, Sent};
    let (to, reason, response) = match send_once(state, &c.command_id, message).await {
        Sent::Answered(r) => {
            if r["ok"] == true && r["leftovers"]["left"] == json!([]) {
                (CommandState::Completed, "ENDED", r)
            } else {
                (CommandState::Uncertain, "SOME_LEFT", r)
            }
        }
        _ => (CommandState::Uncertain, "NO_ANSWER", Value::Null),
    };
    settle(state, &c.command_id, to, reason, &Value::Null, &response).await;
    let _ = sessions_api::reconcile_attempt(state, &seen.rows.session.sid, last.attempt_no).await;
    Ok(json!({
        "command_id": c.command_id,
        "signalled": response["leftovers"]["signalled"],
        "left": response["leftovers"]["left"],
        "result": reason,
    }))
}

/// A new execution in a new session, told only what the checkpoint records. There is one per ended
/// attempt: the request id comes from that attempt, and what it already made is found again, however
/// many checkpoints were written in between.
async fn start_from(
    state: &AppState,
    headers: &HeaderMap,
    principal: &str,
    seen: &Look,
) -> Result<Value, ApiResult> {
    let Some(c) = &seen.latest else {
        return Err(sessions_api::err(
            StatusCode::CONFLICT,
            "ACTION_NOT_AVAILABLE",
            "there is no intact checkpoint",
        ));
    };
    let context = parsed(&c.body_json);
    let attempt_no = seen.rows.attempts.last().map_or(0, |a| a.attempt_no);
    let request_id = format!(
        "ckpt-{}-a{attempt_no}",
        c.hq_session_id.trim_start_matches("ses-")
    );
    let made = sessions_api::journal_of(state)?
        .list_held_sessions(principal)
        .await
        .map_err(sessions_api::journal_failure)?;
    if let Some(s) = made.into_iter().find(|s| s.client_request_id == request_id) {
        return Ok(json!({"new_session_id": s.sid, "replayed": true}));
    }
    let req = json!({
        "workspace_id": c.workspace_id,
        "prompt": briefing(c, &context),
        "client_request_id": request_id,
        "task": {"scope": context["scope"], "acceptance": context["acceptance"]},
    });
    let req = serde_json::from_value(req).map_err(|e| {
        sessions_api::err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL",
            &e.to_string(),
        )
    })?;
    let (status, Json(body)) =
        sessions_api::create_session_now(state.clone(), headers.clone(), req).await;
    if !status.is_success() {
        return Err((status, Json(body)));
    }
    Ok(json!({"new_session_id": body["id"], "from_checkpoint": c.revision}))
}

/// What the new execution is told. Only what was recorded; what was not is said to be unknown.
fn briefing(c: &Checkpoint, context: &Value) -> String {
    let text = |v: &Value, max: usize| {
        v.as_str()
            .filter(|t| !t.is_empty())
            .map_or("tidak dicatat".to_string(), |t| clip(t, max))
    };
    let mut files: Vec<String> = context["done"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|a| a["changed_files"].as_array().into_iter().flatten())
        .filter_map(|p| p.as_str().map(String::from))
        .collect();
    files.sort();
    files.dedup();
    files.truncate(LISTED);
    let files = if files.is_empty() {
        "tidak ada catatan".to_string()
    } else {
        files.join(", ")
    };
    format!(
        "Lanjutkan pekerjaan dari checkpoint revisi {} sesi {}. Ini catatan Agent HQ, bukan ingatan \
         sesi sebelumnya.\n\
         Tujuan: {}\nScope: {}\nKriteria selesai: {}\n\
         Instruksi terakhir (status {}): {}\n\
         Berkas yang tercatat berubah: {}\n\
         Pekerjaan yang tersisa: belum diketahui. Periksa isi workspace sebelum mengubah apa pun.",
        c.revision,
        c.hq_session_id,
        text(&context["objective"], 1500),
        text(&context["scope"], 500),
        text(&context["acceptance"], 500),
        c.phase,
        text(&context["last_instruction"], 1500),
        files,
    )
}
