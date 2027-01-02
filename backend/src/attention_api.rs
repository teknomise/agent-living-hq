//! The Attention Manager (E04.07). Included from `agent-hq-server.rs`.
//!
//! Items are made from what the registry, the command ledger and the runtime's own list say, and
//! closed only on their word:
//!
//! * `observed`: the runtime was asked and listed what it waits for;
//! * `unconfirmed`: it could not be asked, so its requests are no longer offered for an answer;
//! * `settle`: the registry and the ledger are compared with what is open (idempotent, so it can
//!   run after every look, after a restart and on the side);
//! * `queue_waits`: the scheduler says why something waits; most reasons pass by themselves and ask
//!   for nobody.
//!
//! Answering a permission request goes through the same route as the card in the session (E04.06):
//! there is one command per request, whoever answers and however often.

use super::queue_api::Trial;
use super::sessions_api::{err, registry_failure, reply_permission_for, ApiResult};
use super::{auth_error, authenticate_request, ipc_call, is_revoked, require_csrf, AppState};
use agent_hq_backend::attention::{self as store, kind, Attention};
use agent_hq_backend::command_ledger::{
    permission_decision, CommandKind, CommandOut, CommandState,
};
use agent_hq_backend::db::DbError;
use agent_hq_backend::journal::Journal;
use agent_hq_backend::queue_store::QueueOut;
use agent_hq_backend::quota::{self, Limit};
use agent_hq_backend::redact;
use agent_hq_backend::resources::Reason;
use agent_hq_backend::session_state::AttemptPhase;
use agent_hq_backend::session_store::{AgentSessionOut, AttemptOut};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// How many closed items the list returns.
const HISTORY: usize = 100;

/// Queue reasons that only an operator of the host can remove. Everything else passes by itself.
const HOST_NEEDS_SOMEBODY: [&str; 4] = [
    "LIMITS_NOT_ENFORCEABLE",
    "CONTAINMENT_UNVERIFIED",
    "DISK_PRESSURE",
    "CAPACITY_UNKNOWN",
];

/// The decision made about one request: the finished one if there is one, else the last made. The
/// ledger numbers repeated decisions, so they are found by what they are about.
async fn perm_command(
    j: &Journal,
    sid: &str,
    attempt_id: &str,
    rid: &str,
) -> Result<Option<CommandOut>, DbError> {
    let mut all = j.session_commands(sid).await?;
    all.retain(|c| {
        c.command_type == CommandKind::SessionPermission.as_str()
            && c.attempt_id == attempt_id
            && c.target == rid
    });
    all.sort_by_key(|c| (decided(c).is_some(), c.seq));
    Ok(all.pop())
}

fn perm_key(attempt_id: &str, rid: &str) -> String {
    format!("perm:{attempt_id}:{rid}")
}

/// What a finished decision made of its request.
fn decided(c: &CommandOut) -> Option<(&'static str, &'static str)> {
    if c.command_state() != CommandState::Completed {
        return None;
    }
    let decision = permission_decision(c)?;
    let state = if decision == "reject" {
        store::REJECTED
    } else {
        store::RESOLVED
    };
    Some((state, decision))
}

/// A new item for one attempt of a session.
fn item(s: &AgentSessionOut, a: &AttemptOut, kind: &str, source: &str, key: String) -> Attention {
    let native = if a.native_session_id.is_empty() {
        &s.native_session_id
    } else {
        &a.native_session_id
    };
    let actions: &[&str] = match kind {
        kind::PERMISSION => &["approve_once", "reject"],
        kind::FAILURE => &["dismiss"],
        kind::QUOTA => &["retry_now"],
        kind::BLOCKED | kind::RESOURCE => &["cancel_queue"],
        _ => &[],
    };
    Attention {
        attention_id: format!("att-{}", super::random_hex(10)),
        dedupe_key: key,
        kind: kind.into(),
        source: source.into(),
        principal: s.owner_principal.clone(),
        profile_principal: s.profile_principal.clone(),
        profile_revision: s.profile_revision,
        hq_session_id: s.sid.clone(),
        native_session_id: native.clone(),
        attempt_id: a.attempt_id.clone(),
        executor_instance_id: a.executor_instance_id.clone(),
        actions_json: json!(actions).to_string(),
        ..Default::default()
    }
}

fn warn(sid: &str, what: impl std::fmt::Display) {
    eprintln!("[agent-hq-server] attention {sid}: {what}");
}

async fn close(j: &Journal, i: &Attention, state: &str, decision: &str, by: &str, evidence: Value) {
    if let Err(e) = j
        .close_attention(&i.attention_id, state, decision, by, &evidence.to_string())
        .await
    {
        warn(&i.hq_session_id, e);
    }
}

async fn close_decided(j: &Journal, i: &Attention, c: &CommandOut) -> bool {
    let Some((state, decision)) = decided(c) else {
        return false;
    };
    let evidence = json!({
        "source": "command_ledger",
        "command_id": c.command_id,
        "command_state": c.command_state().as_str(),
    });
    close(j, i, state, decision, &c.principal, evidence).await;
    true
}

/// The runtime of `attempt` listed `pending` just now.
pub(super) async fn observed(state: &AppState, sid: &str, attempt: &AttemptOut, pending: &[Value]) {
    let Some(j) = state.journal.clone() else {
        return;
    };
    let session = match j.get_agent_session(sid).await {
        Ok(Some(s)) => s,
        Ok(None) => return,
        Err(e) => return warn(sid, e),
    };
    let mut listed = Vec::new();
    for p in pending {
        let Some(rid) = p["id"].as_str() else {
            continue;
        };
        listed.push(rid);
        let key = perm_key(&attempt.attempt_id, rid);
        // A list from before the answer arrived says nothing about an answered request.
        if let Ok(Some(c)) = perm_command(&j, sid, &attempt.attempt_id, rid).await {
            if decided(&c).is_some() {
                continue;
            }
        }
        let action = p["action"].as_str().unwrap_or("?");
        let mut new = item(&session, attempt, kind::PERMISSION, "runtime", key.clone());
        new.native_request_id = rid.to_string();
        new.reason = format!("Runtime meminta izin: {action}");
        new.detail_json = json!({"action": action, "resources": p["resources"]}).to_string();
        // It was thought gone and the runtime itself still asks.
        if let Err(e) = j.open_attention(&new, &[store::EXPIRED]).await {
            return warn(sid, e);
        }
        // Shown at once, not after the rest of this look.
        super::app_stream::changed();
        if let Ok(Some(known)) = j.attention_by_key(&key).await {
            if let Err(e) = j.verify_attention(&known.attention_id, true).await {
                warn(sid, e);
            }
        }
    }
    let items = match j.session_attention(sid).await {
        Ok(items) => items,
        Err(e) => return warn(sid, e),
    };
    let gone = items.iter().filter(|i| {
        i.kind == kind::PERMISSION
            && i.attempt_id == attempt.attempt_id
            && store::is_active(&i.state)
            && !listed.contains(&i.native_request_id.as_str())
    });
    for i in gone {
        let command = || perm_command(&j, sid, &i.attempt_id, &i.native_request_id);
        match command().await {
            Ok(Some(c)) if close_decided(&j, i, &c).await => continue,
            Ok(Some(c)) if !c.command_state().is_final() => {
                // An answer is on its way, or its result is not known: it stays.
                if let Err(e) = j.verify_attention(&i.attention_id, false).await {
                    warn(sid, e);
                }
                continue;
            }
            Ok(_) => {}
            Err(e) => {
                warn(sid, e);
                continue;
            }
        }
        // This list may be older than the request (two looks at once). Only the runtime itself,
        // asked now, can say that it does not ask any more.
        if asks_still(state, attempt, &i.native_request_id).await != Some(false) {
            continue;
        }
        // Read after the list: an answer given in between is seen here.
        match command().await {
            Ok(Some(c)) if close_decided(&j, i, &c).await => {}
            Ok(Some(c)) if !c.command_state().is_final() => {}
            Ok(_) => {
                let evidence = json!({"source": "runtime", "finding": "no longer asked for"});
                close(&j, i, store::EXPIRED, "", "", evidence).await;
            }
            Err(e) => warn(sid, e),
        }
    }
}

/// What the runtime answers now. `None`: it did not say.
async fn asks_still(state: &AppState, attempt: &AttemptOut, rid: &str) -> Option<bool> {
    let query = json!({
        "protocol_version": 1,
        "type": "QueryState",
        "session_id": attempt.executor_session_id,
        "payload": {"fresh_permissions": true},
    });
    let answer = ipc_call(state, query).await.ok()?;
    let list = answer.pointer("/driver/pending_permissions")?.as_array()?;
    Some(list.iter().any(|p| p["id"] == rid))
}

/// The runtime of this attempt could not be asked, or what it does is not known.
pub(super) async fn unconfirmed(state: &AppState, sid: &str, attempt_no: i64) {
    let Some(j) = state.journal.clone() else {
        return;
    };
    let id = format!("{sid}-a{attempt_no}");
    let Ok(items) = j.session_attention(sid).await else {
        return;
    };
    for i in items
        .iter()
        .filter(|i| i.kind == kind::PERMISSION && i.attempt_id == id)
    {
        if let Err(e) = j.verify_attention(&i.attention_id, false).await {
            warn(sid, e);
        }
    }
}

/// Since when an attempt has been seen as `UNKNOWN` by this process.
fn unknown_since(attempt_id: &str) -> Instant {
    static SEEN: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let mut seen = SEEN
        .get_or_init(Default::default)
        .lock()
        .expect("unknown map poisoned");
    *seen
        .entry(attempt_id.to_string())
        .or_insert_with(Instant::now)
}

/// Compare what is open for a session with what the registry and the ledger say.
pub(super) async fn settle(state: &AppState, sid: &str) {
    let Some(j) = state.journal.clone() else {
        return;
    };
    if let Err(e) = settle_session(state, &j, sid).await {
        warn(sid, e);
    }
}

async fn settle_session(state: &AppState, j: &Journal, sid: &str) -> Result<(), String> {
    let Some(session) = j.get_agent_session(sid).await? else {
        return Ok(());
    };
    let attempts = j.list_attempts(sid).await?;
    let Some(latest) = attempts.last() else {
        return Ok(());
    };
    let items = j.session_attention(sid).await?;
    for i in items.iter().filter(|i| store::is_active(&i.state)) {
        let Some(a) = attempts.iter().find(|a| a.attempt_id == i.attempt_id) else {
            continue;
        };
        let phase = a.attempt_phase();
        let seen = || json!({"source": "registry", "attempt_phase": a.phase});
        match i.kind.as_str() {
            kind::PERMISSION => {
                let sent = perm_command(j, sid, &a.attempt_id, &i.native_request_id).await?;
                if let Some(c) = &sent {
                    if close_decided(j, i, c).await {
                        continue;
                    }
                }
                if phase.is_ended() {
                    let to = if phase == AttemptPhase::Cancelled {
                        store::CANCELLED
                    } else {
                        store::EXPIRED
                    };
                    let mut evidence = seen();
                    if let Some(c) = sent {
                        // Sent, and nothing says it was applied.
                        evidence["answer_sent"] = json!(c.command_state().as_str());
                    }
                    close(j, i, to, "", "", evidence).await;
                }
            }
            kind::FAILURE if a.attempt_id != latest.attempt_id => {
                let mut evidence = seen();
                evidence["superseded_by"] = json!(latest.attempt_id);
                close(j, i, store::SUPERSEDED, "", "", evidence).await;
            }
            kind::RECOVERY
                if !matches!(
                    phase,
                    AttemptPhase::Unknown | AttemptPhase::CancelUnverified
                ) =>
            {
                close(j, i, store::RESOLVED, "", "", seen()).await;
            }
            kind::BLOCKED | kind::RESOURCE if phase != AttemptPhase::Queued => {
                let to = if phase == AttemptPhase::Cancelled {
                    store::CANCELLED
                } else {
                    store::RESOLVED
                };
                close(j, i, to, "", "", seen()).await;
            }
            _ => {}
        }
    }

    let stuck = match latest.attempt_phase() {
        AttemptPhase::CancelUnverified => {
            Some("Penghentian diminta, tetapi belum terbukti berhenti.")
        }
        AttemptPhase::Unknown
            if unknown_since(&latest.attempt_id).elapsed() >= state.attention_grace =>
        {
            Some("Keadaan eksekusi belum dapat dipastikan.")
        }
        _ => None,
    };
    if let Some(why) = stuck {
        let key = format!("recovery:{}", latest.attempt_id);
        let mut new = item(&session, latest, kind::RECOVERY, "registry", key);
        new.reason = why.into();
        new.detail_json = json!({"attempt_phase": latest.phase}).to_string();
        j.open_attention(&new, &[store::RESOLVED])
            .await
            .map_err(|e| e.to_string())?;
    }

    if latest.attempt_phase() == AttemptPhase::Failed
        && latest.ended_ms >= j.attention_since_ms().await?
    {
        // What a human turned down is no surprise to them.
        let refused = j.session_commands(sid).await?.iter().any(|c| {
            c.attempt_id == latest.attempt_id
                && permission_decision(c) == Some("reject")
                && c.command_state() == CommandState::Completed
        });
        if !refused {
            let key = format!("failure:{}", latest.attempt_id);
            let mut new = item(&session, latest, kind::FAILURE, "registry", key);
            new.reason = "Eksekusi berakhir dengan kegagalan.".into();
            new.detail_json = latest.exit_json.clone();
            j.open_attention(&new, &[])
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Everything with something open is compared again: what happened while nobody looked.
pub(super) async fn sweep(state: &AppState) {
    let Some(j) = state.journal.clone() else {
        return;
    };
    match j.sessions_with_attention().await {
        Ok(sids) => {
            for sid in sids {
                settle(state, &sid).await;
            }
        }
        Err(e) => warn("-", e),
    }
}

/// The scheduler found that `e` waits for `why`. Waiting for a slot or a workspace is not a matter
/// for anybody.
/// Ask once per owner and model, and only where waiting will not help: a login that is refused, a
/// quota with no time of recovery. `held` = what waits for that now, in the order of the queue.
pub(super) async fn quota_waits(j: &Journal, held: &[(QueueOut, Limit)]) {
    // One key per problem, whoever waits for it now: cancelling an entry does not make a new one.
    let mut wanted: Vec<(String, &QueueOut, &Limit)> = Vec::new();
    for (e, l) in held.iter().filter(|(_, l)| l.needs_somebody()) {
        let key = format!("quota:{}:{}:{}", e.principal, l.model, l.status);
        if !wanted.iter().any(|(known, ..)| *known == key) {
            wanted.push((key, e, l));
        }
    }
    let open = match j.active_of_kind(kind::QUOTA).await {
        Ok(open) => open,
        Err(e) => return warn("quota", format!("{e:?}")),
    };
    for i in open
        .iter()
        .filter(|i| !wanted.iter().any(|(key, ..)| *key == i.dedupe_key))
    {
        let evidence = json!({"source": "scheduler", "finding": "the condition no longer holds"});
        close(j, i, store::RESOLVED, "", "", evidence).await;
    }
    for (key, e, l) in wanted {
        let shown = open.iter().find(|i| i.dedupe_key == key);
        if shown.is_some_and(|i| i.attempt_id == e.attempt_id) {
            continue;
        }
        let (Ok(Some(s)), Ok(Some(a))) = (
            j.get_agent_session(&e.hq_session_id).await,
            j.get_attempt(&e.attempt_id).await,
        ) else {
            continue;
        };
        let mut new = item(&s, &a, kind::QUOTA, "scheduler", key);
        new.reason = if l.status == quota::AUTH_REQUIRED {
            "Login ke penyedia model ditolak. Perbarui login, lalu coba lagi."
        } else {
            "Kuota penyedia model habis dan waktu pemulihannya tidak diketahui."
        }
        .into();
        new.detail_json =
            json!({"code": quota::hold_code(&l.status), "model": l.model}).to_string();
        if let Some(i) = shown {
            if let Err(err) = j.move_attention(&i.attention_id, &new).await {
                warn(&e.hq_session_id, err);
            }
            continue;
        }
        let reopen = [store::RESOLVED, store::CANCELLED, store::SUPERSEDED];
        if let Err(err) = j.open_attention(&new, &reopen).await {
            warn(&e.hq_session_id, err);
        }
    }
}

pub(super) async fn queue_waits(state: &AppState, j: &Journal, e: &QueueOut, why: &[Reason]) {
    let waited = agent_hq_backend::events::now_ms() as i64 - e.enqueued_ms;
    let long = waited >= state.attention_grace.as_millis() as i64;
    let needs = why.iter().find_map(|r| {
        if r.code == "WORKSPACE_UNAVAILABLE" {
            Some((
                kind::BLOCKED,
                r.code,
                "Folder workspace tidak dapat dipakai.",
            ))
        } else if long && HOST_NEEDS_SOMEBODY.contains(&r.code) {
            Some((
                kind::RESOURCE,
                r.code,
                "Server tidak dapat menjalankan instruksi ini.",
            ))
        } else {
            None
        }
    });
    let Ok(items) = j.session_attention(&e.hq_session_id).await else {
        return;
    };
    let key = |k: &str| format!("{k}:{}", e.attempt_id);
    let wanted = needs.map(|n| key(n.0));
    for i in items.iter().filter(|i| {
        i.attempt_id == e.attempt_id
            && [kind::BLOCKED, kind::RESOURCE].contains(&i.kind.as_str())
            && store::is_active(&i.state)
            && Some(&i.dedupe_key) != wanted.as_ref()
    }) {
        let evidence = json!({"source": "scheduler", "finding": "the condition no longer holds"});
        close(j, i, store::RESOLVED, "", "", evidence).await;
    }
    let Some((kind, code, text)) = needs else {
        return;
    };
    let (Ok(Some(s)), Ok(Some(a))) = (
        j.get_agent_session(&e.hq_session_id).await,
        j.get_attempt(&e.attempt_id).await,
    ) else {
        return;
    };
    let mut new = item(&s, &a, kind, "scheduler", key(kind));
    new.reason = text.into();
    new.detail_json = json!({"code": code}).to_string();
    if let Err(err) = j.open_attention(&new, &[store::RESOLVED]).await {
        warn(&e.hq_session_id, err);
    }
}

/// Why an answer to this request is not taken, if it is not. Asked before a command is made, so a
/// request that is over cannot be approved by whoever still shows its card.
pub(super) async fn refuses_answer(
    j: &Journal,
    sid: &str,
    attempt_id: &str,
    rid: &str,
) -> Option<ApiResult> {
    // A decision that exists already is answered by the ledger, which knows what came of it.
    match perm_command(j, sid, attempt_id, rid).await {
        Ok(Some(_)) => return None,
        Ok(None) => {}
        Err(e) => return Some(registry_failure(&e.into())),
    }
    let item = j.attention_by_key(&perm_key(attempt_id, rid)).await;
    match item {
        Ok(Some(i)) if i.state == store::UNVERIFIED => Some(err(
            StatusCode::CONFLICT,
            "ATTENTION_UNVERIFIED",
            "it is not known whether the runtime still asks this; nothing was sent",
        )),
        Ok(Some(i)) if !store::is_active(&i.state) => Some(closed()),
        Ok(_) => None,
        Err(e) => Some(registry_failure(&e.into())),
    }
}

fn closed() -> ApiResult {
    err(
        StatusCode::CONFLICT,
        "ATTENTION_CLOSED",
        "this request is over; nothing was sent",
    )
}

/// The contract for the list, the HUD and the notifications of E05.
fn view(i: &Attention) -> Value {
    // What was asked and what failed quote the runtime: cleaned on the way out (E05 batch 5.4).
    let parsed = |t: &str| {
        let mut v = serde_json::from_str::<Value>(t).unwrap_or(Value::Null);
        redact::value(&mut v);
        v
    };
    let known = |t: &str| (!t.is_empty()).then(|| t.to_string());
    let time = |t: i64| (t > 0).then_some(t);
    let can = [store::OPEN, store::ACKNOWLEDGED].contains(&i.state.as_str());
    json!({
        "id": i.attention_id,
        "kind": i.kind,
        "source": i.source,
        "state": i.state,
        "active": store::is_active(&i.state),
        "reason": redact::text(&i.reason),
        "detail": parsed(&i.detail_json),
        "actions": if can { parsed(&i.actions_json) } else { json!([]) },
        "session_id": i.hq_session_id,
        "native_session_id": known(&i.native_session_id),
        "attempt_id": i.attempt_id,
        "executor_instance_id": known(&i.executor_instance_id),
        "native_request_id": known(&i.native_request_id),
        "owner": i.principal,
        "agent_profile": {"principal": i.profile_principal, "revision": i.profile_revision},
        "created_ms": i.created_ms,
        "updated_ms": i.updated_ms,
        "acknowledged_ms": time(i.acknowledged_ms),
        "resolved_ms": time(i.resolved_ms),
        "resolved_by": known(&i.resolved_by),
        "decision": known(&i.decision),
        "evidence": parsed(&i.evidence_json),
    })
}

async fn signed_in(
    state: &AppState,
    headers: &HeaderMap,
    mutating: bool,
) -> Result<String, ApiResult> {
    let (principal, via_cookie) = authenticate_request(state, headers)
        .await
        .map_err(auth_error)?;
    if mutating {
        require_csrf(headers, via_cookie).map_err(auth_error)?;
    }
    if is_revoked(state, &principal) {
        return Err(err(StatusCode::FORBIDDEN, "REVOKED", "principal revoked"));
    }
    Ok(principal)
}

fn journal(state: &AppState) -> Result<std::sync::Arc<Journal>, ApiResult> {
    state.journal.clone().ok_or_else(|| {
        err(
            StatusCode::SERVICE_UNAVAILABLE,
            "JOURNAL_UNAVAILABLE",
            "session registry is not available",
        )
    })
}

/// Everything that is open, then what was closed last.
pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult {
    let principal = match signed_in(&state, &headers, false).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let j = match journal(&state) {
        Ok(j) => j,
        Err(e) => return e,
    };
    match j.attention_held_by(&principal).await {
        Ok(all) => (StatusCode::OK, Json(listing(&all))),
        Err(e) => registry_failure(&e.into()),
    }
}

/// The list as the browser gets it, asked for or pushed.
pub(super) fn listing(all: &[Attention]) -> Value {
    let (active, mut over): (Vec<_>, Vec<_>) = all.iter().partition(|i| store::is_active(&i.state));
    over.sort_by_key(|i| std::cmp::Reverse(i.resolved_ms));
    over.truncate(HISTORY);
    let count = |s: &str| active.iter().filter(|i| i.state == s).count();
    let items: Vec<Value> = active.iter().chain(&over).map(|i| view(i)).collect();
    json!({
        "items": items,
        "counts": {
            "active": active.len(),
            "open": count(store::OPEN),
            "acknowledged": count(store::ACKNOWLEDGED),
            "unverified": count(store::UNVERIFIED),
        },
    })
}

/// The item, if it is the caller's.
async fn mine(j: &Journal, principal: &str, id: &str) -> Result<Attention, ApiResult> {
    match j.attention(id).await {
        Ok(Some(i)) if i.principal == principal => {
            // E05.5.1.1: nothing of a session in a workspace that was taken away.
            let session = j
                .get_agent_session(&i.hq_session_id)
                .await
                .map_err(|e| registry_failure(&e.into()))?;
            if let Some(s) = session {
                let taken = j
                    .workspace_taken(principal, &s.workspace_id)
                    .await
                    .map_err(|e| registry_failure(&e.into()))?;
                if taken {
                    return Err(super::sessions_api::workspace_withdrawn());
                }
            }
            Ok(i)
        }
        Ok(Some(_)) => Err(err(
            StatusCode::FORBIDDEN,
            "FORBIDDEN",
            "owned by another principal",
        )),
        Ok(None) => Err(err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown item")),
        Err(e) => Err(registry_failure(&e.into())),
    }
}

async fn now_view(j: &Journal, id: &str) -> ApiResult {
    match j.attention(id).await {
        Ok(Some(i)) => (StatusCode::OK, Json(view(&i))),
        Ok(None) => err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown item"),
        Err(e) => registry_failure(&e.into()),
    }
}

pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let found = async {
        let principal = signed_in(&state, &headers, false).await?;
        let j = journal(&state)?;
        let i = mine(&j, &principal, &id).await?;
        let mut shown = view(&i);
        // Told before it is asked for, about the owner's own work only.
        if i.kind == kind::QUOTA && store::is_active(&i.state) {
            let (model, sessions) = reach(&state, &j, &i).await?;
            shown["impact"] = json!({"model": model, "sessions": sessions});
        }
        Ok::<_, ApiResult>((StatusCode::OK, Json(shown)))
    };
    found.await.unwrap_or_else(|e| e)
}

pub async fn acknowledge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let done = async {
        let principal = signed_in(&state, &headers, true).await?;
        let j = journal(&state)?;
        mine(&j, &principal, &id).await?;
        j.acknowledge_attention(&id, &principal)
            .await
            .map_err(|e| registry_failure(&e))?;
        Ok::<_, ApiResult>(now_view(&j, &id).await)
    };
    done.await.unwrap_or_else(|e| e)
}

fn unread(e: String) -> ApiResult {
    warn("quota", e);
    err(
        StatusCode::SERVICE_UNAVAILABLE,
        "REGISTRY_UNAVAILABLE",
        "what waits for the provider could not be read",
    )
}

/// The model a quota item is about, and how many of its owner's sessions wait for it.
async fn reach(state: &AppState, j: &Journal, i: &Attention) -> Result<(String, usize), ApiResult> {
    let detail: Value = serde_json::from_str(&i.detail_json).unwrap_or_default();
    let model = detail["model"].as_str().unwrap_or("").to_string();
    let sessions = super::queue_api::quota_reach(state, j, &i.principal, &model)
        .await
        .map_err(unread)?;
    Ok((model, sessions))
}

#[derive(Deserialize)]
pub struct Answer {
    /// `approve_once`, `reject`, `dismiss` or `retry_now`.
    action: String,
    /// For `retry_now`: the number of sessions the person was told it reaches.
    #[serde(default)]
    affected: Option<usize>,
}

pub async fn respond(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<Answer>,
) -> ApiResult {
    let done = async {
        let principal = signed_in(&state, &headers, true).await?;
        let j = journal(&state)?;
        let i = mine(&j, &principal, &id).await?;
        let decision = match (i.kind.as_str(), req.action.as_str()) {
            (kind::PERMISSION, "approve_once") => "once",
            (kind::PERMISSION, "reject") => "reject",
            (kind::FAILURE, "dismiss") => {
                if store::is_active(&i.state) {
                    let evidence = json!({"source": "human", "action": "dismiss"});
                    close(&j, &i, store::RESOLVED, "dismiss", &principal, evidence).await;
                } else if i.decision != "dismiss" {
                    return Err(closed());
                }
                return Ok(now_view(&j, &id).await);
            }
            (kind::QUOTA, "retry_now") => {
                if store::is_active(&i.state) {
                    let (model, sessions) = reach(&state, &j, &i).await?;
                    if req.affected.is_some_and(|n| n != sessions) {
                        return Err(err(
                            StatusCode::CONFLICT,
                            "IMPACT_CHANGED",
                            "the number of sessions this is about has changed",
                        ));
                    }
                    // One instruction is sent to find out. The item stays until the provider
                    // has answered.
                    let trial =
                        super::queue_api::try_once(&state, &j, &principal, &model, &i.attempt_id)
                            .await
                            .map_err(unread)?;
                    match trial {
                        Trial::Sent => {}
                        Trial::NothingWaits => {
                            return Err(err(
                                StatusCode::CONFLICT,
                                "NOTHING_WAITING",
                                "no instruction of yours waits for this model",
                            ))
                        }
                        Trial::UnderWay => {
                            return Err(err(
                                StatusCode::CONFLICT,
                                "PROBE_UNDER_WAY",
                                "another instruction is already finding out",
                            ))
                        }
                    }
                } else if i.decision != "retry_now" {
                    return Err(closed());
                }
                return Ok(now_view(&j, &id).await);
            }
            _ => {
                return Err(err(
                    StatusCode::BAD_REQUEST,
                    "INVALID_ACTION",
                    "this item does not offer that",
                ))
            }
        };
        // Said again after it ended: the same answer is the same answer, another one is refused.
        if !store::is_active(&i.state) {
            return if i.decision == decision {
                Ok(now_view(&j, &id).await)
            } else {
                Err(closed())
            };
        }
        let (status, Json(body)) = reply_permission_for(
            state.clone(),
            headers,
            i.hq_session_id.clone(),
            i.native_request_id.clone(),
            decision,
            i.attempt_id.clone(),
        )
        .await;
        if !status.is_success() {
            return Err((status, Json(body)));
        }
        settle(&state, &i.hq_session_id).await;
        Ok(now_view(&j, &id).await)
    };
    done.await.unwrap_or_else(|e| e)
}
