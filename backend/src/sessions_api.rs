//! E03 session API (browser-mediated native OpenCode sessions).
//!
//! Included from `agent-hq-server.rs` (`#[path]` module) so it shares AppState and the auth /
//! IPC helpers. There is exactly one route to the Executor: `send_once` (the same
//! idempotent intent -> authenticated IPC path used by POST /executions). Since E04.06 every
//! command (instruction, permission reply, stop) goes through the command ledger: `commands_api`.
//!
//! Rules enforced here (AHQ-E03 T1-T6):
//! * the browser sends only {workspace_id, prompt, client_request_id}; the server resolves the
//!   workspace to a canonical directory directly under the configured root and hands the
//!   Executor a single directory name. No path, model, or native id is ever taken from the
//!   browser.
//! * native session id + model are recorded only when the runtime reported them.
//! * phases come from the Executor (reaped exit / cancellation report); an ACK never means
//!   COMPLETED. A phase that cannot be proven is stored as UNKNOWN.
//! * follow-up = a new Executor spawn carrying the verified native id (`--session`); recovery
//!   only ever QUERIES the Executor, it never re-dispatches.

use super::app_stream::{self, Which};
use super::attention_api;
use super::commands_api::{
    command_problem, command_view, detached, joined, send_once, settle, settle_by_effect, Sent,
};
use super::continuity_api;
use super::queue_api;
use super::{
    auth_error, authenticate_request, ipc_call, is_revoked, mirror_new_events, random_hex,
    require_csrf, send_spawn, spawn_payload, AppState, SpawnRequest,
};
use agent_hq_backend::command_ledger::{
    absence_is_proof, command_digest, ledger_mark, permission_decision, permission_digest,
    CommandKind, CommandOut, CommandState, NewCommand, Opened, PERMISSION_DECISIONS, STILL_PENDING,
};
use agent_hq_backend::db::DbError;
use agent_hq_backend::liveness::{lifecycle, retry_pause_ms, Facts, Link, Slots};
use agent_hq_backend::queue_store::Enqueue;
use agent_hq_backend::quota;
use agent_hq_backend::redact;
use agent_hq_backend::request_identity::{clip, task_text, RequestPayload};
use agent_hq_backend::resources::{
    decide, Amounts, Held, Reason, Report, SLOT_EXHAUSTED, UNRESOLVED_EXECUTION,
};
use agent_hq_backend::runtime::Source;
use agent_hq_backend::session_state::{
    AttemptPhase, EvidenceSource, Freshness, RegistryError, TerminalEvidence,
    LEDGER_ABSENT_GRACE_MS, NEVER_SPAWNED_CODES, NOT_SPAWNED, TRANSIENT_REFUSALS,
};
use agent_hq_backend::session_store::{
    AgentSessionOut, AttemptOut, AttemptReport, Holder, NewAttempt, NewSession, Observation,
    OpenOutcome, RegisterOutcome, Reporter, Reservation, SessionRows,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const MAX_PROMPT_BYTES: usize = 16_000;
const MAX_OUTPUT_BYTES: usize = 2 * 1024 * 1024;

/// E03.07: optional human-written task framing. The objective is always the prompt itself; the
/// browser never supplies a path, model, native id or revision.
#[derive(Deserialize, Default)]
pub struct TaskSpec {
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    acceptance: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateSessionRequest {
    workspace_id: String,
    prompt: String,
    client_request_id: String,
    #[serde(default)]
    task: Option<TaskSpec>,
}

#[derive(Deserialize)]
pub struct MessageRequest {
    prompt: String,
    client_request_id: String,
    /// The latest attempt the sender saw. Stated: refused when a later one exists (E05.07).
    #[serde(default)]
    attempt_id: Option<String>,
}

pub(super) type ApiResult = (StatusCode, Json<Value>);

pub(super) fn err(status: StatusCode, code: &str, message: &str) -> ApiResult {
    (status, Json(json!({"error": message, "error_code": code})))
}

pub(super) fn valid_request_id(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn clean_prompt(raw: &str) -> Result<String, ApiResult> {
    let prompt = raw.trim();
    if prompt.is_empty() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "EMPTY_PROMPT",
            "prompt must not be empty",
        ));
    }
    if prompt.len() > MAX_PROMPT_BYTES || prompt.contains('\0') {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "INVALID_PROMPT",
            "prompt too long or contains NUL",
        ));
    }
    Ok(prompt.to_string())
}

pub(super) async fn authenticate(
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

pub(super) fn journal_of(
    state: &AppState,
) -> Result<&std::sync::Arc<agent_hq_backend::journal::Journal>, ApiResult> {
    state.journal.as_ref().ok_or_else(|| {
        err(
            StatusCode::SERVICE_UNAVAILABLE,
            "JOURNAL_UNAVAILABLE",
            "journal unavailable",
        )
    })
}

/// Server-side workspace resolution (T2). The returned value is a single directory name that
/// is re-validated against the configured root on every dispatch (symlink swap / removal).
pub(super) fn resolve_workspace_dir(
    state: &AppState,
    canonical_path: &str,
) -> Result<String, ApiResult> {
    let Some(root) = state.workspace_root.clone() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "WORKSPACE_ROOT_NOT_CONFIGURED",
            "workspace root not configured",
        ));
    };
    let canon = std::fs::canonicalize(canonical_path).map_err(|_| {
        err(
            StatusCode::CONFLICT,
            "WORKSPACE_GONE",
            "registered workspace directory no longer exists",
        )
    })?;
    if !canon.is_dir() || canon == root || canon.parent() != Some(root.as_path()) {
        return Err(err(
            StatusCode::FORBIDDEN,
            "WORKSPACE_OUTSIDE_ROOT",
            "workspace is not a direct child of the configured root",
        ));
    }
    canon
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_string())
        .ok_or_else(|| {
            err(
                StatusCode::FORBIDDEN,
                "WORKSPACE_OUTSIDE_ROOT",
                "invalid workspace name",
            )
        })
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

/// Identity of an Executor answer, exactly as the Executor stated it (absent = empty = unknown).
fn reporter_of<'a>(resp: &'a Value, executor_sid: &'a str) -> Reporter<'a> {
    // An end that was written into the ledger is the word of the Executor that owned the process and
    // saw it end; whoever reads it out adds nothing to it (E04.02).
    let word = if resp["recorded_end"] == true {
        "spawn_instance_id"
    } else {
        "executor_instance_id"
    };
    Reporter {
        executor_session_id: executor_sid,
        instance_id: str_of(resp, word),
        spawn_instance_id: str_of(resp, "spawn_instance_id"),
    }
}

/// `registry_rev` / identity violations are logged by callers; an invalid transition must never
/// be swallowed into a "success" answer.
pub(super) fn registry_failure(e: &RegistryError) -> ApiResult {
    match e {
        RegistryError::InvalidTransition { .. } => err(
            StatusCode::CONFLICT,
            "INVALID_STATE_TRANSITION",
            &e.to_string(),
        ),
        RegistryError::Conflict(_) => {
            err(StatusCode::CONFLICT, "REGISTRY_CONFLICT", &e.to_string())
        }
        RegistryError::NotFound(_) => err(StatusCode::NOT_FOUND, "NOT_FOUND", &e.to_string()),
        RegistryError::EvidenceRejected(_) => {
            err(StatusCode::CONFLICT, "EVIDENCE_REJECTED", &e.to_string())
        }
        RegistryError::StaleReport(_) => err(StatusCode::CONFLICT, "STALE_REPORT", &e.to_string()),
        RegistryError::Unresolved(_) => {
            err(StatusCode::CONFLICT, "ATTEMPT_UNRESOLVED", &e.to_string())
        }
        // The stored data refuses this write; sending the request again does not help.
        RegistryError::Constraint(_) => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "REGISTRY_CONSTRAINT",
            &e.to_string(),
        ),
        RegistryError::Timeout(_) => err(
            StatusCode::GATEWAY_TIMEOUT,
            "JOURNAL_TIMEOUT",
            &e.to_string(),
        ),
        RegistryError::Unavailable(_) => err(
            StatusCode::SERVICE_UNAVAILABLE,
            "JOURNAL_UNAVAILABLE",
            &e.to_string(),
        ),
        RegistryError::Db(_) => err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &e.to_string()),
    }
}

/// The same mapping for a read or single write that failed in the database.
pub(super) fn journal_failure(e: DbError) -> ApiResult {
    registry_failure(&e.into())
}

/// A row that was just written, or that the caller has just seen, is not there any more.
fn vanished(what: &str) -> ApiResult {
    err(
        StatusCode::BAD_GATEWAY,
        "JOURNAL_ERROR",
        &format!("{what} vanished"),
    )
}

/// An attempt is terminal only when its PHASE ended with evidence (COMPLETED / FAILED /
/// CANCELLED). `ended_ms` is a timestamp, not a verdict: `UNKNOWN` and `CANCEL_UNVERIFIED`
/// attempts are never terminal, whatever `ended_ms` says (R2A F1).
fn is_terminal(attempt: &AttemptOut) -> bool {
    attempt.attempt_phase().is_ended()
}

fn attempt_view(a: &AttemptOut) -> Value {
    let terminal = is_terminal(a);
    // E05 batch 5.4: what is kept stays as it was; what a browser is shown of it is cleaned.
    let shown = |text: &str| {
        let mut v = serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
        redact::value(&mut v);
        v
    };
    let exit = shown(&a.exit_json);
    let report = shown(&a.report_json);
    json!({
        "attempt_id": a.attempt_id,
        "attempt_no": a.attempt_no,
        "executor_session_id": if a.executor_session_id.is_empty() { Value::Null } else { json!(a.executor_session_id) },
        // R2B F2: the Executor process that spawned this attempt (null = unknown, older row).
        "executor_instance_id": if a.executor_instance_id.is_empty() { Value::Null } else { json!(a.executor_instance_id) },
        // Executor ledger epoch: ledger rollback marker, NOT a process generation (null = not reported).
        "executor_epoch": if a.executor_epoch > 0 { json!(a.executor_epoch) } else { Value::Null },
        "command_id": a.command_id,
        "prompt": a.prompt,
        "phase": a.phase,
        "terminal": terminal,
        // R2A: an unresolved attempt (running, unknown, cancel_unverified) blocks new execution.
        "blocks_new_execution": !terminal,
        // `null` = no stop was requested; `false` = requested but NOT verified.
        "stop_verified": match a.attempt_phase() {
            AttemptPhase::Cancelled => json!(true),
            AttemptPhase::CancelUnverified => json!(false),
            _ => Value::Null,
        },
        "note": match a.attempt_phase() {
            AttemptPhase::CancelUnverified => json!(
                "Permintaan berhenti dikirim, tetapi penghentian proses belum terverifikasi; eksekusi baru diblokir."
            ),
            AttemptPhase::Queued => json!(
                "Menunggu giliran; belum ada proses yang dijalankan."
            ),
            AttemptPhase::Unknown if report.is_object() => json!(
                "Runtime sudah berhenti, tetapi proses yang dijalankannya belum terbukti berhenti; eksekusi baru diblokir sampai proses itu selesai."
            ),
            AttemptPhase::Unknown => json!(
                "Status eksekusi tidak dapat dibuktikan; eksekusi baru diblokir sampai ada bukti."
            ),
            _ => Value::Null,
        },
        "native_session_id": if a.native_session_id.is_empty() { Value::Null } else { json!(a.native_session_id) },
        "started_ms": a.started_ms,
        // `null` on an ended attempt = the end time was never recorded (damaged older row).
        "ended_ms": if terminal && a.ended_ms > 0 { json!(a.ended_ms) } else { Value::Null },
        "last_seq": a.last_seq,
        // Terminal attempts carry their persisted transcript; a running attempt's live text
        // comes from the WebSocket snapshot + events (authoritative head_seq).
        // An unverified stop is not terminal, but the transcript stored at that moment is kept.
        "output": if terminal || a.attempt_phase() == AttemptPhase::CancelUnverified { json!(redact::transcript(&a.output, a.output_truncated)) } else { Value::Null },
        "output_truncated": a.output_truncated,
        // E03.07: what actually changed in the workspace during this attempt (hashes), computed by
        // the Control Plane from the filesystem, never from the model's own claims.
        "evidence": shown(&a.evidence_json),
        "exit": exit,
        "report": report,
        "spawn_count": a.spawn_count,
    })
}

pub(super) fn session_summary(s: &AgentSessionOut) -> Value {
    json!({
        "id": s.sid,
        "workspace_id": s.workspace_id,
        "workspace_name": s.workspace_name,
        "runtime": s.runtime,
        "native_session_id": if s.native_session_id.is_empty() { Value::Null } else { json!(s.native_session_id) },
        // Never guessed: empty until the runtime reported it.
        "model": if s.model.is_empty() { Value::Null } else { json!(s.model) },
        "status": s.status,
        "title": s.title,
        "created_ms": s.created_ms,
        "last_activity_ms": s.last_activity_ms,
        "event_cursor": s.event_cursor,
        // E04.01 registry: execution state, connection state and freshness are three separate
        // facts. `status` is kept (E03 contract) and equals `execution_state`.
        "execution_state": s.status,
        "connection_state": s.connection().as_str(),
        "freshness": Freshness::derive(
            s.execution_state(),
            s.last_observed_ms,
            agent_hq_backend::events::now_ms() as i64
        )
        .as_str(),
        "last_observed_ms": if s.last_observed_ms > 0 { json!(s.last_observed_ms) } else { Value::Null },
        "registry_rev": s.registry_rev,
        "profile": if s.profile_principal.is_empty() {
            Value::Null
        } else {
            json!({"principal": s.profile_principal, "revision": s.profile_revision})
        },
    })
}

fn session_view(s: &AgentSessionOut, attempts: &[AttemptOut]) -> Value {
    let mut v = session_summary(s);
    v["work_context"] = serde_json::from_str::<Value>(&s.work_context_json).unwrap_or(Value::Null);
    // Runtime completion is never work acceptance: only a human can accept (later epics).
    v["acceptance"] = json!({
        "status": "NOT_ASSESSED",
        "note": "Eksekusi selesai bukan berarti pekerjaan diterima; menunggu penilaian manusia."
    });
    v["attempts"] = Value::Array(attempts.iter().map(attempt_view).collect());
    // E04.01: the six identities, never conflated. The active attempt is the one that has not
    // ended (the registry guarantees at most one).
    let active = attempts.iter().find(|a| !is_terminal(a));
    let latest = active.or(attempts.last());
    v["identity"] = json!({
        "hq_session_id": s.sid,
        "agent_profile": if s.profile_principal.is_empty() { Value::Null } else { json!({"principal": s.profile_principal, "revision": s.profile_revision}) },
        "native_session_id": if s.native_session_id.is_empty() { Value::Null } else { json!(s.native_session_id) },
        "workspace_id": s.workspace_id,
        "active_attempt_id": active.map(|a| json!(a.attempt_id)).unwrap_or(Value::Null),
        "unresolved_attempt_ids": attempts.iter().filter(|a| !is_terminal(a)).map(|a| json!(a.attempt_id)).collect::<Vec<_>>(),
        "new_execution_blocked": active.is_some(),
        "executor": latest.map(|a| json!({
            "session_id": if a.executor_session_id.is_empty() { Value::Null } else { json!(a.executor_session_id) },
            "instance_id": if a.executor_instance_id.is_empty() { Value::Null } else { json!(a.executor_instance_id) },
            "epoch": if a.executor_epoch > 0 { json!(a.executor_epoch) } else { Value::Null },
        })).unwrap_or(Value::Null),
    });
    v
}

/// Find the provider/model the runtime itself reported inside its JSON events (if any).
fn find_model(text: &str) -> Option<String> {
    fn search(v: &Value) -> Option<String> {
        match v {
            Value::Object(map) => {
                let model = map
                    .get("modelID")
                    .or_else(|| map.get("modelId"))
                    .and_then(|m| m.as_str())
                    .filter(|m| !m.is_empty());
                if let Some(model) = model {
                    let provider = map
                        .get("providerID")
                        .or_else(|| map.get("providerId"))
                        .and_then(|p| p.as_str())
                        .filter(|p| !p.is_empty());
                    return Some(match provider {
                        Some(p) => format!("{p}/{model}"),
                        None => model.to_string(),
                    });
                }
                map.values().find_map(search)
            }
            Value::Array(items) => items.iter().find_map(search),
            _ => None,
        }
    }
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('{') {
            if let Ok(v) = serde_json::from_str::<Value>(t) {
                if let Some(m) = search(&v) {
                    return Some(m);
                }
            }
        }
    }
    None
}

/// Rebuild the full transcript of one Executor stream from its spool (EventFeed paging).
/// Returns (text, truncated) where truncated means the spool no longer starts at seq 1
/// (retention) or the size cap was hit — never silently complete.
async fn assemble_output(state: &AppState, executor_sid: &str) -> Option<(String, bool)> {
    let mut after = 0u64;
    let mut text = String::new();
    let mut truncated = false;
    let mut first_page = true;
    loop {
        let req = json!({
            "protocol_version": 1,
            "type": "EventFeed",
            "session_id": executor_sid,
            "payload": {"after_seq": after, "limit": 500},
        });
        let resp = ipc_call(state, req).await.ok()?;
        if resp.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            return None;
        }
        if first_page {
            first_page = false;
            if resp.get("oldest_seq").and_then(|v| v.as_u64()).unwrap_or(1) > 1 {
                truncated = true;
            }
        }
        let events = resp
            .get("events")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if events.is_empty() {
            break;
        }
        for event in &events {
            let seq = event
                .get("stream_seq")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if seq > after {
                after = seq;
            }
            let chunk_owned: Option<String> = match event.get("event_type").and_then(|v| v.as_str())
            {
                Some("pty.output") => event
                    .pointer("/payload/text")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                // E03: official server API events, one JSON line each.
                Some("opencode.event") => event.pointer("/payload/event").map(|e| format!("{e}\n")),
                _ => None,
            };
            {
                if let Some(chunk) = chunk_owned.as_deref() {
                    if text.len() + chunk.len() > MAX_OUTPUT_BYTES {
                        truncated = true;
                    } else {
                        text.push_str(chunk);
                    }
                }
            }
        }
        let head = resp.get("head_seq").and_then(|v| v.as_u64()).unwrap_or(0);
        if after >= head {
            break;
        }
    }
    Some((text, truncated))
}

/// E03.07: bounded workspace manifest (relative path -> (size, sha256)). Hidden entries, VCS and
/// dependency folders are skipped; symlinks are never followed; large files record size only.
pub(super) fn workspace_manifest(
    dir: &std::path::Path,
) -> (std::collections::BTreeMap<String, (u64, String)>, bool) {
    use sha2::{Digest, Sha256};
    let mut out = std::collections::BTreeMap::new();
    let mut truncated = false;
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    while let Some((cur, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.')
                || ["node_modules", "target", "__pycache__"].contains(&name.as_str())
            {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if depth < 6 {
                    stack.push((entry.path(), depth + 1));
                } else {
                    truncated = true;
                }
                continue;
            }
            if out.len() >= 3000 {
                truncated = true;
                continue;
            }
            let rel = entry
                .path()
                .strip_prefix(dir)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(name);
            let hash = if meta.len() > 2 * 1024 * 1024 {
                "not-hashed-large".to_string()
            } else {
                match std::fs::read(entry.path()) {
                    Ok(bytes) => {
                        let digest = Sha256::digest(&bytes);
                        digest.iter().map(|b| format!("{b:02x}")).collect()
                    }
                    Err(_) => "unreadable".to_string(),
                }
            };
            out.insert(rel, (meta.len(), hash));
        }
    }
    (out, truncated)
}

pub(super) async fn workspace_dir_of(
    state: &AppState,
    workspace_id: &str,
) -> Option<std::path::PathBuf> {
    let journal = state.journal.as_ref()?;
    let ws = journal.get_workspace(workspace_id).await.ok()??;
    std::fs::canonicalize(&ws.canonical_path).ok()
}

async fn capture_baseline(state: &AppState, workspace_id: &str, attempt_id: &str) {
    let (Some(dir), Some(journal)) = (
        workspace_dir_of(state, workspace_id).await,
        state.journal.clone(),
    ) else {
        return;
    };
    let Ok((files, truncated)) =
        tokio::task::spawn_blocking(move || workspace_manifest(&dir)).await
    else {
        return;
    };
    let map: serde_json::Map<String, Value> = files
        .into_iter()
        .map(|(k, (size, sha))| (k, json!([size, sha])))
        .collect();
    let doc = json!({"captured_ms": agent_hq_backend::events::now_ms(), "files": map, "truncated": truncated});
    if let Err(e) = journal
        .set_attempt_baseline(attempt_id, &doc.to_string())
        .await
    {
        eprintln!(
            "[agent-hq-server] baseline of {} not stored: {e}",
            attempt_id
        );
    }
}

/// Compare the workspace now with the baseline taken at dispatch and persist the result.
async fn record_evidence(state: &AppState, workspace_id: &str, attempt: &AttemptOut) {
    if attempt.baseline_json.is_empty() {
        return;
    }
    let (Some(dir), Some(journal)) = (
        workspace_dir_of(state, workspace_id).await,
        state.journal.clone(),
    ) else {
        return;
    };
    let Ok((after, truncated_after)) =
        tokio::task::spawn_blocking(move || workspace_manifest(&dir)).await
    else {
        return;
    };
    let base: Value = serde_json::from_str(&attempt.baseline_json).unwrap_or(Value::Null);
    let before = base
        .get("files")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let (mut added, mut modified, mut removed, mut unchanged) =
        (Vec::new(), Vec::new(), Vec::new(), 0usize);
    for (path, (size, sha)) in &after {
        match before.get(path).and_then(|v| v.as_array()) {
            None => added.push(json!({"path": path, "size": size, "sha256": sha})),
            Some(old) if old.get(1).and_then(|v| v.as_str()) != Some(sha.as_str()) => modified
                .push(
                    json!({"path": path, "size": size, "sha256": sha, "before_sha256": old.get(1)}),
                ),
            Some(_) => unchanged += 1,
        }
    }
    for path in before.keys() {
        if !after.contains_key(path) {
            removed.push(json!(path));
        }
    }
    let doc = json!({
        "captured_ms": agent_hq_backend::events::now_ms(),
        "baseline_ms": base.get("captured_ms"),
        "added": added, "modified": modified, "removed": removed, "unchanged_count": unchanged,
        "truncated": truncated_after || base.get("truncated").and_then(|v| v.as_bool()).unwrap_or(false),
    });
    if let Err(e) = journal
        .set_attempt_evidence(&attempt.attempt_id, &doc.to_string())
        .await
    {
        eprintln!(
            "[agent-hq-server] workspace evidence of {} not stored: {e}",
            attempt.attempt_id
        );
    }
}

fn pending_cache() -> &'static Mutex<std::collections::HashMap<String, Vec<Value>>> {
    static P: OnceLock<Mutex<std::collections::HashMap<String, Vec<Value>>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

/// Permintaan izin native yang menunggu jawaban manusia (diturunkan dari Executor tiap rekonsiliasi).
fn set_pending(sid: &str, list: Vec<Value>) {
    let mut map = pending_cache().lock().expect("pending cache poisoned");
    if list.is_empty() {
        map.remove(sid);
    } else {
        map.insert(sid.to_string(), list);
    }
}

fn pending_of(sid: &str) -> Vec<Value> {
    pending_cache()
        .lock()
        .expect("pending cache poisoned")
        .get(sid)
        .cloned()
        .unwrap_or_default()
}

/// What the Executor last said about the runtime of an attempt (`runtime` object). Like the pending
/// requests: a view, lost on a restart and rebuilt by the next look.
fn observed_cache() -> &'static Mutex<std::collections::HashMap<String, Value>> {
    static O: OnceLock<Mutex<std::collections::HashMap<String, Value>>> = OnceLock::new();
    O.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

fn set_observed(attempt_id: &str, runtime: &Value) {
    let mut map = observed_cache().lock().expect("observed cache poisoned");
    if runtime.is_object() {
        map.insert(attempt_id.to_string(), runtime.clone());
    } else {
        map.remove(attempt_id);
    }
}

pub(super) fn observed_of(attempt_id: &str) -> Value {
    let map = observed_cache().lock().expect("observed cache poisoned");
    map.get(attempt_id).cloned().unwrap_or(Value::Null)
}

/// Keep the reason of a disturbance with the attempt. Failing to is no reason to stop.
async fn disturb(
    journal: &agent_hq_backend::journal::Journal,
    attempt: &AttemptOut,
    code: Option<&str>,
    detail: &str,
) {
    if let Err(e) = journal.note_disturbance(attempt, code, detail).await {
        eprintln!(
            "[agent-hq-server] {}: disturbance {code:?} not stored: {e}",
            attempt.attempt_id
        );
    }
}

/// What an answer about an unresolved attempt says about why it is unresolved.
fn disturbance_in(attempt: &AttemptOut, resp: &Value) -> Option<(&'static str, String)> {
    let bound = attempt.executor_instance_id.as_str();
    let speaking = str_of(resp, "executor_instance_id");
    if resp["recorded_end"] != true && !bound.is_empty() && speaking != bound {
        let left = resp["runtime"]["survivors"].as_array().map_or(0, Vec::len);
        return Some((
            "EXECUTOR_REPLACED",
            format!(
                "started by Executor {bound}, which is gone; {left} process(es) of it still found"
            ),
        ));
    }
    let report = resp.get("report").filter(|r| r.is_object())?;
    TerminalEvidence::report_is_verified_clean(report)
        .err()
        .map(|why| {
            let code = match str_of(report, "ended_by") {
                "cancel" | "executor_shutdown" => "STOP_NOT_VERIFIED",
                _ => "RUNTIME_END_UNVERIFIED",
            };
            (code, why)
        })
}

fn watchers() -> &'static Mutex<HashSet<String>> {
    static W: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    W.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Outcome of one reconciliation pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Recon {
    /// The attempt ended with evidence.
    Terminal,
    /// Observed alive (starting / running): poll fast.
    Live,
    /// Unresolved (unknown / cancel_unverified): needs evidence, poll slowly.
    Unresolved,
    /// The attempt row does not exist: nothing to watch.
    Gone,
}

/// One reconciliation pass over one attempt: ask the Executor, then hand its answer to the registry,
/// which applies it to attempt, session and claim in one transaction (R2B F3/F4). The Executor is
/// always asked OUTSIDE any transaction. Never dispatches.
pub(super) async fn reconcile_attempt(
    state: &AppState,
    sid: &str,
    attempt_no: i64,
) -> Result<Recon, String> {
    let outcome = reconcile_once(state, sid, attempt_no).await;
    if matches!(outcome, Err(_) | Ok(Recon::Unresolved)) {
        attention_api::unconfirmed(state, sid, attempt_no).await;
    }
    attention_api::settle(state, sid).await;
    continuity_api::observe(state, sid).await;
    app_stream::changed();
    outcome
}

/// What the Executor says of a workspace: which configuration chooses the model of a new session,
/// and which provider keys and endpoints it uses instead of the shared ones.
#[derive(Clone)]
pub(super) struct Route {
    pub route: String,
    /// The model the configuration names, if it can be said; empty otherwise.
    pub model: String,
    pub sources: Sources,
}

impl Route {
    /// The models a new session would get here now; empty where nobody can say.
    pub fn defaults_of<'a>(asked: Option<&'a Route>, limits: &'a [quota::Limit]) -> Vec<&'a str> {
        let named = asked.map(|r| r.model.as_str()).filter(|m| !m.is_empty());
        let route = asked.map(|r| r.route.as_str()).filter(|r| !r.is_empty());
        quota::defaults_of(limits, named, route)
    }

    pub fn source(&self, provider: &str) -> Source {
        self.sources.get(provider).cloned().unwrap_or_default()
    }
}

pub(super) type Sources = std::collections::BTreeMap<String, Source>;

fn learned() -> &'static std::sync::Mutex<HashMap<String, Sources>> {
    static LEARNED: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Sources>>> =
        std::sync::OnceLock::new();
    LEARNED.get_or_init(Default::default)
}

fn learn_sources(workspace_id: &str, sources: &Sources) {
    learned()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(workspace_id.to_string(), sources.clone());
}

/// What the Executor last said of a workspace, for what is only shown; `None` = it has not.
pub(super) fn known_sources(workspace_id: &str) -> Option<Sources> {
    let learned = learned().lock().unwrap_or_else(|p| p.into_inner());
    learned.get(workspace_id).cloned()
}

/// What the runtime reported about its provider while it ran `attempt` (E04.10).
/// The digest of the configuration that would choose the model of a new session in this workspace,
/// asked of the Executor. `None`: it cannot be asked now.
pub(super) async fn route_of(
    state: &AppState,
    journal: &agent_hq_backend::journal::Journal,
    workspace_id: &str,
) -> Option<Route> {
    let w = journal.get_workspace(workspace_id).await.ok()??;
    let dir = resolve_workspace_dir(state, &w.canonical_path).ok()?;
    let request = json!({
        "protocol_version": 1,
        "type": "RouteQuery",
        "session_id": "",
        "payload": {"workdir": dir},
    });
    let answer = ipc_call(state, request).await.ok()?;
    let route = Route {
        route: answer["route"].as_str().unwrap_or("").to_string(),
        model: answer["model"].as_str().unwrap_or("").to_string(),
        sources: serde_json::from_value(answer["sources"].clone()).ok()?,
    };
    learn_sources(workspace_id, &route.sources);
    Some(route)
}

async fn observe_provider(
    state: &AppState,
    journal: &agent_hq_backend::journal::Journal,
    attempt: &AttemptOut,
    driver: &Value,
) -> Result<(), String> {
    let report = &driver["provider"];
    if !report.is_object() {
        return Ok(());
    }
    let model = driver["model"].as_str().unwrap_or("");
    let event_id = str_of(report, "event_id");
    let observed_ms = report["observed_ms"].as_i64().unwrap_or(0);
    // The first instruction of a session goes to whatever a new session gets, under the
    // configuration the Executor saw when it started it.
    let route = match attempt.attempt_no {
        1 => driver["route"].as_str().unwrap_or(""),
        _ => "",
    };
    let provider = model.split('/').next().unwrap_or("");
    let source: Source =
        serde_json::from_value(driver["sources"][provider].clone()).unwrap_or_default();
    // Whose instruction the report is about: only they are told of it in particular.
    let owner = journal
        .get_agent_session(&attempt.sid)
        .await
        .map_err(|e| format!("{e:?}"))?
        .map(|s| s.owner_principal)
        .unwrap_or_default();
    if report["ok"] == true {
        return journal
            .limit_succeeded(
                model,
                route,
                &source,
                &owner,
                &attempt.attempt_id,
                event_id,
                observed_ms,
            )
            .await
            .map_err(|e| format!("{e:?}"));
    }
    let report = quota::Report {
        event_id: event_id.to_string(),
        error_type: str_of(report, "type").to_string(),
        message: str_of(report, "message").to_string(),
        retry_after_ms: report["retry_after_ms"].as_i64(),
        next_retry_ms: report["next_retry_ms"].as_i64(),
        observed_ms,
    };
    let limits = journal.limits().await.map_err(|e| format!("{e:?}"))?;
    let Some(status) = quota::status_of(&report.error_type) else {
        return Ok(());
    };
    let (credential, endpoint) = quota::scope_of(status, &source);
    let before = limits
        .iter()
        .find(|l| l.model == model && l.credential == credential && l.endpoint == endpoint);
    let Some(mut row) = quota::Limit::after(
        before,
        model,
        &attempt.attempt_id,
        &report,
        state.quota_backoff_ms,
    ) else {
        return Ok(());
    };
    row.credential = credential;
    row.endpoint = endpoint;
    row.principal = owner;
    row.routes = quota::routes_of(limits.iter().filter(|l| l.model == model));
    row.chosen_by(route);
    journal
        .put_limit(&row)
        .await
        .map_err(|e| format!("{e:?}"))?;
    eprintln!(
        "[agent-hq-server] provider {model}: {} ({})",
        row.status, row.error_type
    );
    Ok(())
}

async fn reconcile_once(state: &AppState, sid: &str, attempt_no: i64) -> Result<Recon, String> {
    let journal = state
        .journal
        .clone()
        .ok_or_else(|| "journal unavailable".to_string())?;
    // The revision is read before the attempt and before the Executor is asked: whatever is
    // written meanwhile is newer than this pass.
    let revision = || async {
        Ok::<_, String>(
            journal
                .get_agent_session(sid)
                .await?
                .map(|s| (s.registry_rev, s.workspace_id)),
        )
    };
    let Some((mut basis, workspace_id)) = revision().await? else {
        return Ok(Recon::Gone);
    };
    let attempts = journal.list_attempts(sid).await?;
    let Some(attempt) = attempts.into_iter().find(|a| a.attempt_no == attempt_no) else {
        return Ok(Recon::Gone);
    };
    if is_terminal(&attempt) {
        return Ok(Recon::Terminal);
    }
    if attempt.attempt_phase() == AttemptPhase::Queued {
        // Never sent: there is nothing to ask the Executor.
        return Ok(Recon::Gone);
    }
    let was = attempt.attempt_phase();
    // 1) Dispatch outcome not yet known (lost ACK / CP crash / acknowledgement not persisted): ask
    //    the Executor ledger by the command id. NEVER spawn from here.
    let mut executor_sid = attempt.executor_session_id.clone();
    if executor_sid.is_empty() {
        let (never_spawned, in_progress, runtime);
        let mut q = json!({
            "protocol_version": 1,
            "type": "QueryState",
            "payload": {"idempotency_key": attempt.command_id},
        });
        if let Some(c) = journal.command(&attempt.command_id).await? {
            q["payload"]["ledger_mark"] = ledger_mark(&c);
        }
        match ipc_call(state, q.clone()).await {
            Ok(resp) if resp.get("ok").and_then(|v| v.as_bool()) == Some(true) => {
                executor_sid = str_of(&resp, "session_id").to_string();
                never_spawned = resp["never_spawned"] == true;
                in_progress = resp["in_progress"] == true;
                runtime = resp["runtime"].clone();
                if !executor_sid.is_empty() {
                    journal
                        .attempt_mark_dispatched(
                            &attempt.attempt_id,
                            &executor_sid,
                            resp.get("spawn_count")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0),
                            // The epoch at dispatch is not known here, so it is not guessed.
                            0,
                            // The instance that spawned it, from the ledger record itself — not the
                            // instance answering now.
                            str_of(&resp, "spawn_instance_id"),
                        )
                        .await?;
                    basis = revision().await?.map_or(basis, |(rev, _)| rev);
                }
            }
            Ok(resp) if str_of(&resp, "error_code") == "NOT_FOUND" => {
                return resolve_never_dispatched(state, &journal, &attempt, q, &resp).await;
            }
            Ok(_) => return Ok(Recon::Live),
            Err(m) => {
                let link = super::executor_seen(state).link;
                disturb(&journal, &attempt, Some(link.disturbance()), "").await;
                return Err(m);
            }
        }
        if executor_sid.is_empty() && never_spawned {
            // The refusal answer was lost, but the Executor recorded that nothing was created.
            settle_refusal(
                &journal,
                &attempt,
                NOT_SPAWNED,
                "",
                &json!({"error_code": NOT_SPAWNED}),
            )
            .await?;
            return Ok(Recon::Terminal);
        }
        if executor_sid.is_empty() {
            if in_progress {
                return Ok(Recon::Live);
            }
            // The Executor stopped between "attempted" and "started": a process may exist.
            set_observed(&attempt.attempt_id, &runtime);
            let why = "the Executor stopped while it was starting the runtime";
            disturb(&journal, &attempt, Some("START_INTERRUPTED"), why).await;
            return mark_unknown(&journal, &attempt).await;
        }
    }
    // 2) Ask the Executor for the authoritative state of the running/finished process.
    let q = json!({
        "protocol_version": 1,
        "type": "QueryState",
        "session_id": executor_sid,
        "payload": {"idempotency_key": attempt.command_id, "may_be_busy": true},
    });
    let resp = match ipc_call(state, q).await {
        Ok(resp) => resp,
        Err(message) => {
            // HQ cannot reach the Executor: say so in the registry (connection state), do not
            // guess an execution outcome.
            let link = super::executor_seen(state).link;
            disturb(&journal, &attempt, Some(link.disturbance()), "").await;
            let _ = journal
                .record_observation(
                    sid,
                    &attempt.attempt_id,
                    Some(basis),
                    Observation::ExecutorUnreachable,
                )
                .await;
            return Err(message);
        }
    };
    // E04.10: before this pass can end the attempt and so free the queue behind it.
    // What is learned about a provider is extra: failing to store it must not keep the end of the
    // attempt from being recorded, and with it the slot and the workspace.
    if let Err(e) = observe_provider(state, &journal, &attempt, &resp["driver"]).await {
        eprintln!("[agent-hq-server] session {sid}: provider state not stored: {e}");
    }
    let boot = str_of(&resp, "host_boot_id");
    // An end that was recorded AND proven speaks for itself; an unproven one does not stand in the
    // way of the proof a new boot gives.
    let proven = resp["recorded_end"] == true
        && TerminalEvidence::report_is_verified_clean(&resp["report"]).is_ok();
    if !boot.is_empty() && !proven {
        if attempt.host_boot_id.is_empty() {
            // Only the instance that spawned it can say in which boot that was.
            if str_of(&resp, "spawn_instance_id") == str_of(&resp, "executor_instance_id") {
                journal
                    .set_attempt_boot(&attempt.attempt_id, boot)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        } else if attempt.host_boot_id != boot {
            // No evidence of the workspace is taken now: whatever happened to it since the
            // processes died would be counted as theirs.
            return end_rebooted(&journal, &attempt, &executor_sid, &resp).await;
        }
    }
    if str_of(&resp, "error_code") == "NOT_FOUND" {
        // It was started, and the ledger that knew of it is gone. Nobody else can say how it is.
        let why = "the ledger that knew this execution is not there any more";
        disturb(&journal, &attempt, Some("LEDGER_NOT_COMPARABLE"), why).await;
        if was == AttemptPhase::CancelUnverified {
            return observe_only(&journal, sid, &attempt.attempt_id, basis).await;
        }
        return mark_unknown(&journal, &attempt).await;
    }
    if resp.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return Err(format!("executor query failed: {resp}"));
    }
    if resp["busy"] == true {
        // The measurement of before stays what it was.
        let mut runtime = resp["runtime"].clone();
        if runtime.is_object() {
            runtime["resources"] = usage_of(&executor_sid);
        }
        set_observed(&attempt.attempt_id, &runtime);
        // Somebody is ending it right now; how that went comes with a later answer.
        superseded_ok(
            journal
                .record_observation(sid, &attempt.attempt_id, Some(basis), Observation::Executor)
                .await,
        )?;
        return Ok(Recon::Live);
    }
    // "It waits for an answer" is shown together with the question, further down, not before it.
    let asks = resp["runtime"]["state"] == "waiting_permission";
    if !asks {
        set_observed(&attempt.attempt_id, &resp["runtime"]);
    }
    if resp["runtime"]["resources"].is_object() {
        set_usage(&executor_sid, &resp["runtime"]["resources"]);
    }
    let disturbance = disturbance_in(&attempt, &resp);
    disturb(
        &journal,
        &attempt,
        disturbance.as_ref().map(|d| d.0),
        disturbance.as_ref().map_or("", |d| &d.1),
    )
    .await;
    mirror_new_events(state, &executor_sid).await;
    let reporter = reporter_of(&resp, &executor_sid);
    let phase = resp
        .get("phase")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN");
    let native = str_of(&resp, "opencode_session_id");
    let head_seq = resp.get("head_seq").and_then(|v| v.as_i64()).unwrap_or(0);
    let tail = str_of(&resp, "output_tail");
    let driver_model = resp
        .pointer("/driver/model")
        .and_then(|v| v.as_str())
        .filter(|m| !m.is_empty())
        .map(String::from);
    let model = driver_model
        .clone()
        .or_else(|| find_model(tail))
        .unwrap_or_default();
    let pending = resp
        .pointer("/driver/pending_permissions")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let observed = AttemptReport {
        attempt_id: &attempt.attempt_id,
        to: AttemptPhase::Unknown,
        reporter: Some(reporter),
        basis_rev: Some(basis),
        native_session_id: native,
        model: &model,
        last_seq: head_seq,
        output: "",
        output_truncated: false,
        exit_json: "",
        report_json: "",
        evidence: None,
        obs: Observation::Executor,
    };
    let claimed = AttemptPhase::from_executor(phase);
    if claimed.is_ended() {
        let (output, truncated) = match assemble_output(state, &executor_sid).await {
            Some(pair) => pair,
            // Spool unreadable: keep the bounded tail and say so.
            None => (tail.to_string(), true),
        };
        let exit = resp
            .get("direct_exit")
            .map(|v| v.to_string())
            .unwrap_or_default();
        let report = resp
            .get("report")
            .map(|v| v.to_string())
            .unwrap_or_default();
        let model_full = driver_model
            .or_else(|| find_model(&output))
            .unwrap_or_else(|| model.clone());
        // Evidence first: the attempt must never be visibly terminal without it.
        record_evidence(state, &workspace_id, &attempt).await;
        // R2A F8: the Executor's report is offered as evidence; the registry decides.
        let ev = TerminalEvidence {
            source: if claimed == AttemptPhase::Cancelled {
                EvidenceSource::ExecutorCancel
            } else {
                EvidenceSource::ExecutorExit
            },
            command_id: attempt.command_id.clone(),
            executor_session_id: executor_sid.clone(),
            executor_instance_id: reporter.instance_id.to_string(),
            reason: format!("executor_phase_{phase}"),
            exit: resp.get("direct_exit").filter(|v| !v.is_null()).cloned(),
            report: resp.get("report").filter(|v| !v.is_null()).cloned(),
        };
        let ended = AttemptReport {
            to: claimed,
            // An end is final: it stays true whatever was written since it was asked.
            basis_rev: None,
            model: &model_full,
            output: &output,
            output_truncated: truncated,
            exit_json: &exit,
            report_json: &report,
            evidence: Some(&ev),
            ..observed
        };
        let why = match journal.apply_report(&ended).await {
            Ok(()) => {
                set_pending(sid, Vec::new());
                set_observed(&attempt.attempt_id, &Value::Null);
                set_usage(&executor_sid, &Value::Null);
                return Ok(Recon::Terminal);
            }
            Err(e @ (RegistryError::EvidenceRejected(_) | RegistryError::StaleReport(_))) => e,
            Err(other) => return Err(other.to_string()),
        };
        // The report does not prove the whole boundary ended: stay unresolved, keep the claim,
        // keep the report for the human.
        if !matches!(was, AttemptPhase::Unknown | AttemptPhase::CancelUnverified) {
            eprintln!("[agent-hq-server] terminal report for {sid}#{attempt_no} refused: {why}");
        }
        if was == AttemptPhase::CancelUnverified {
            return observe_only(&journal, sid, &attempt.attempt_id, basis).await;
        }
        return match journal
            .apply_report(&AttemptReport {
                model: &model_full,
                report_json: &report,
                ..observed
            })
            .await
        {
            Err(RegistryError::StaleReport(_)) => distrust(&journal, &attempt).await,
            other => superseded_ok(other).map(|()| Recon::Unresolved),
        };
    }
    // An unverified cancellation is resolved only by cancel evidence: whatever else the Executor
    // reports (including a later "running") must not demote or settle it.
    if was == AttemptPhase::CancelUnverified {
        return observe_only(&journal, sid, &attempt.attempt_id, basis).await;
    }
    // Only phases HQ can account for are stored; anything else is UNKNOWN (never "finished").
    let to = match claimed {
        p @ (AttemptPhase::Running | AttemptPhase::ReconciledRunning) => p,
        _ => AttemptPhase::Unknown,
    };
    // Why it is unknown (R4: the runtime ended, processes of it did not) is shown to the human.
    let report = resp
        .get("report")
        .filter(|v| v.is_object())
        .map(|v| v.to_string())
        .unwrap_or_default();
    match journal
        .apply_report(&AttemptReport {
            to,
            report_json: &report,
            ..observed
        })
        .await
    {
        Ok(()) => {
            // Recorded before it is shown, so that whoever sees a card can answer it.
            if to != AttemptPhase::Unknown {
                attention_api::observed(state, sid, &attempt, &pending).await;
            }
            set_pending(sid, pending);
            if asks {
                set_observed(&attempt.attempt_id, &resp["runtime"]);
            }
        }
        Err(RegistryError::StaleReport(why)) => {
            eprintln!("[agent-hq-server] report for {sid}#{attempt_no} refused: {why}");
            return distrust(&journal, &attempt).await;
        }
        Err(e) => superseded_ok(Err(e))?,
    }
    Ok(if to == AttemptPhase::Unknown {
        Recon::Unresolved
    } else {
        Recon::Live
    })
}

/// The host has booted again since this was started (E04.09): nothing of it can be alive, with or
/// without a boundary. It ends as failed, and says that the work was not checked.
async fn end_rebooted(
    journal: &agent_hq_backend::journal::Journal,
    attempt: &AttemptOut,
    executor_sid: &str,
    resp: &Value,
) -> Result<Recon, String> {
    let exit = json!({"error": "the host booted again while this ran; its work was not checked",
                      "error_code": "HOST_REBOOTED"})
    .to_string();
    let ev = TerminalEvidence {
        source: EvidenceSource::HostRebooted,
        command_id: attempt.command_id.clone(),
        executor_session_id: executor_sid.to_string(),
        executor_instance_id: str_of(resp, "executor_instance_id").to_string(),
        reason: "HOST_REBOOTED".to_string(),
        exit: None,
        report: Some(json!({"host_boot_id": resp["host_boot_id"]})),
    };
    let ends_as = if attempt.attempt_phase() == AttemptPhase::CancelUnverified {
        AttemptPhase::Cancelled
    } else {
        AttemptPhase::Failed
    };
    journal
        .attempt_update(
            &attempt.attempt_id,
            ends_as,
            "",
            0,
            "",
            false,
            &exit,
            "",
            Some(&ev),
        )
        .await?;
    set_observed(&attempt.attempt_id, &Value::Null);
    set_usage(executor_sid, &Value::Null);
    Ok(Recon::Terminal)
}

/// Losing to a newer write is not a failure of a repeated observation: the registry already holds
/// something newer, and the next pass asks the Executor again.
fn superseded_ok(result: Result<(), RegistryError>) -> Result<(), String> {
    match result {
        Ok(()) | Err(RegistryError::Conflict(_)) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

async fn observe_only(
    journal: &agent_hq_backend::journal::Journal,
    sid: &str,
    attempt_id: &str,
    basis: i64,
) -> Result<Recon, String> {
    superseded_ok(
        journal
            .record_observation(sid, attempt_id, Some(basis), Observation::Executor)
            .await,
    )?;
    Ok(Recon::Unresolved)
}

/// The Executor that answers is not the one this attempt is bound to, and what it says cannot be
/// attributed to this attempt: the outcome is unknown. The claim is kept.
async fn distrust(
    journal: &agent_hq_backend::journal::Journal,
    attempt: &AttemptOut,
) -> Result<Recon, String> {
    mark_unknown(journal, attempt).await
}

async fn mark_unknown(
    journal: &agent_hq_backend::journal::Journal,
    attempt: &AttemptOut,
) -> Result<Recon, String> {
    if attempt.attempt_phase() != AttemptPhase::Unknown {
        journal
            .attempt_update(
                &attempt.attempt_id,
                AttemptPhase::Unknown,
                "",
                0,
                "",
                false,
                "",
                "",
                None,
            )
            .await?;
    }
    Ok(Recon::Unresolved)
}

/// The Executor ledger has no record of this command. That ends the attempt as "never ran" (FAILED,
/// no redispatch) only when it is certain that it cannot run later either:
///
/// * never sent: the right to send it is withdrawn in the database first, so nobody can send it;
/// * sent, or perhaps sent: the ledger must be the very one the command was bound to, and its id is
///   closed there first, so a delivery that is still on its way is refused.
///
/// Neither depends on what this process remembers (E04.06). Otherwise the outcome stays unknown and
/// the claim is kept. An in-flight dispatch gets a window before any of this.
async fn resolve_never_dispatched(
    state: &AppState,
    journal: &agent_hq_backend::journal::Journal,
    attempt: &AttemptOut,
    mut query: Value,
    absent: &Value,
) -> Result<Recon, String> {
    let not_comparable = || async {
        let why = "the ledger that could tell whether this ran is not there any more";
        disturb(journal, attempt, Some("LEDGER_NOT_COMPARABLE"), why).await;
        mark_unknown(journal, attempt).await
    };
    let Some(command) = journal.command(&attempt.command_id).await? else {
        return not_comparable().await;
    };
    let state_now = command.command_state();
    let unsent = matches!(state_now, CommandState::Accepted | CommandState::Rejected);
    if !unsent && !absence_is_proof(&command, &absent["ledger"]) {
        return not_comparable().await;
    }
    let age = (agent_hq_backend::events::now_ms() as i64) - attempt.started_ms;
    if age <= LEDGER_ABSENT_GRACE_MS {
        return Ok(Recon::Live);
    }
    let mut by = str_of(absent, "executor_instance_id").to_string();
    if state_now == CommandState::Accepted {
        let withdrawn = journal.command_withdraw(&command.command_id).await?;
        if !withdrawn {
            return Ok(Recon::Live);
        }
    } else if !unsent {
        query["payload"]["void_if_absent"] = json!(true);
        let closed = ipc_call(state, query).await?;
        // Another answer means that it did arrive in the meantime, or that the ledger changed.
        if closed["never_spawned"] != true || !absence_is_proof(&command, &closed["ledger"]) {
            return Ok(Recon::Live);
        }
        by = str_of(&closed, "executor_instance_id").to_string();
    }
    let exit = json!({"error": "dispatch was never recorded by the Executor"}).to_string();
    // Authoritative ledger absence (NOT_FOUND by command id) after the grace window, with no
    // Executor session ever recorded: provably never ran.
    let ev = TerminalEvidence {
        source: EvidenceSource::LedgerAbsent,
        command_id: attempt.command_id.clone(),
        executor_session_id: String::new(),
        executor_instance_id: by,
        reason: "NOT_FOUND".to_string(),
        exit: None,
        report: None,
    };
    journal
        .attempt_update(
            &attempt.attempt_id,
            AttemptPhase::Failed,
            "",
            0,
            "",
            false,
            &exit,
            "",
            Some(&ev),
        )
        .await?;
    Ok(Recon::Terminal)
}

/// How long a watcher waits before it looks again; `None` = it is done. `outcome` is `None` after
/// an error. Errors never end it (R2B F4): a process may be running, and this watcher is what
/// binds and settles the attempt. It only slows down.
fn watcher_pause(outcome: Option<&Recon>, errors: u32) -> Option<Duration> {
    let ms = match outcome {
        Some(Recon::Terminal | Recon::Gone) => return None,
        // Needs evidence, not frequency: do not hammer the registry every 400 ms.
        Some(Recon::Unresolved) => 2_000,
        Some(Recon::Live) => 400,
        None => retry_pause_ms(errors),
    };
    Some(Duration::from_millis(ms))
}

fn spawn_watcher(state: AppState, sid: String, attempt_no: i64) {
    let key = format!("{sid}#{attempt_no}");
    {
        let mut set = watchers().lock().expect("watchers poisoned");
        if !set.insert(key.clone()) {
            return;
        }
    }
    tokio::spawn(async move {
        let mut errors = 0u32;
        loop {
            let outcome = reconcile_attempt(&state, &sid, attempt_no).await;
            match &outcome {
                Ok(_) => errors = 0,
                Err(message) => {
                    errors = errors.saturating_add(1);
                    if errors == 1 {
                        eprintln!("[agent-hq-server] reconcile {sid}#{attempt_no}: {message}");
                    }
                }
            }
            let Some(pause) = watcher_pause(outcome.as_ref().ok(), errors) else {
                break;
            };
            if outcome.is_err() {
                // Not every interval, but at once when the Executor is back.
                let back = state.executor_back.notified();
                let _ = tokio::time::timeout(pause, back).await;
            } else {
                tokio::time::sleep(pause).await;
            }
        }
        watchers().lock().expect("watchers poisoned").remove(&key);
        queue_api::ring();
    });
}

/// A stop command ended without proof while nobody was there to record it for the attempt.
pub(super) async fn note_unverified_stop(
    journal: &agent_hq_backend::journal::Journal,
    c: &CommandOut,
) {
    let _ = journal
        .attempt_update(
            &c.attempt_id,
            AttemptPhase::CancelUnverified,
            "",
            0,
            "",
            false,
            "",
            "",
            None,
        )
        .await;
}

/// What the runtime itself says about a permission reply whose outcome was lost. Its own event
/// names the decision that was applied. A request it still lists a while after the reply ended has
/// not been answered; a list from before that says nothing.
pub(super) async fn find_native_reply(
    state: &AppState,
    journal: &agent_hq_backend::journal::Journal,
    c: &CommandOut,
) -> Option<(CommandState, &'static str)> {
    let attempt = journal.get_attempt(&c.attempt_id).await.ok()??;
    let decided = || async {
        let (events, _) = assemble_output(state, &attempt.executor_session_id).await?;
        let event = events
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|e| {
                e["type"] == "permission.replied" && e["data"]["requestID"] == c.target.as_str()
            })?;
        Some(
            if event["data"]["reply"].as_str() == permission_decision(c) {
                (CommandState::Completed, "CONFIRMED_BY_RUNTIME")
            } else {
                (CommandState::Rejected, "OTHER_DECISION_APPLIED")
            },
        )
    };
    if let Some(found) = decided().await {
        return Some(found);
    }
    tokio::time::sleep(STILL_PENDING_AFTER).await;
    let live = ipc_call(
        state,
        json!({
            "protocol_version": 1,
            "type": "QueryState",
            "session_id": attempt.executor_session_id,
            "payload": {"fresh_permissions": true},
        }),
    )
    .await
    .ok();
    // Read after the list: a reply applied in between is seen here.
    if let Some(found) = decided().await {
        return Some(found);
    }
    let waiting = live?;
    let waiting = waiting.pointer("/driver/pending_permissions")?.as_array()?;
    waiting
        .iter()
        .any(|p| p["id"] == c.target.as_str())
        .then_some((CommandState::Uncertain, STILL_PENDING))
}

/// A reply that ended without an answer has this long to show up in the runtime's own list.
const STILL_PENDING_AFTER: std::time::Duration = std::time::Duration::from_millis(1_500);

/// CP restart: every non-terminal attempt is reconciled by QUERYING the Executor. Nothing is
/// ever re-dispatched here.
pub async fn reconcile_open_attempts_on_start(state: &AppState) {
    let Some(journal) = state.journal.clone() else {
        return;
    };
    match journal.list_open_attempts().await {
        Ok(open) => {
            for attempt in open {
                eprintln!(
                    "[agent-hq-server] reconciling open attempt {}#{} phase={}",
                    attempt.sid, attempt.attempt_no, attempt.phase
                );
                spawn_watcher(state.clone(), attempt.sid.clone(), attempt.attempt_no);
            }
        }
        Err(message) => eprintln!("[agent-hq-server] open-attempt scan failed: {message}"),
    }
}

/// Dispatch one attempt through the shared spawn path. Several requests may try at the same time,
/// also in different processes: the command ledger lets one of them send, once.
///
/// The spawn is an external effect between two registry writes, never inside one. Whatever happens
/// after the request may have reached the Executor — an error answer, a lost ACK, or a failure to
/// store the acknowledgement — is NOT evidence that nothing runs: the attempt keeps its claim and a
/// watcher settles it from the Executor ledger by command id. Nothing is dispatched twice.
pub(super) async fn dispatch_attempt(
    state: &AppState,
    principal: &str,
    session: &AgentSessionOut,
    attempt: &AttemptOut,
    workdir_name: &str,
) -> Result<(), ApiResult> {
    let journal = journal_of(state)?.clone();
    // It may have been settled or acknowledged since the caller looked.
    match journal.get_attempt(&attempt.attempt_id).await {
        Ok(Some(now)) if is_terminal(&now) || !now.executor_session_id.is_empty() => return Ok(()),
        Ok(Some(_)) => {}
        Ok(None) => return Err(err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown attempt")),
        Err(m) => return Err(journal_failure(m)),
    }
    // Only an attempt that was certainly not sent yet, in a session without contradictions, may be
    // sent (R2C F7). Everything else is settled by asking the Executor, never by sending again.
    match journal.may_dispatch(&attempt.attempt_id).await {
        Ok(true) => {}
        Ok(false) => {
            spawn_watcher(state.clone(), session.sid.clone(), attempt.attempt_no);
            return Ok(());
        }
        Err(e) => return Err(registry_failure(&e)),
    }
    let watch = || spawn_watcher(state.clone(), session.sid.clone(), attempt.attempt_no);
    // Both reservations come first; the scheduler makes them (E04.03, E04.04). An instruction from
    // before there was a queue may have none: it is looked up and settled, not sent.
    let reserved = Reservation::from(attempt);
    let writer = journal
        .writer_of(&attempt.attempt_id)
        .await
        .map_err(journal_failure)?;
    if reserved.policy_revision.is_empty() || writer.is_none_or(|w| w.state != "HELD") {
        watch();
        return Ok(());
    }
    if attempt.baseline_json.is_empty() {
        capture_baseline(state, &session.workspace_id, &attempt.attempt_id).await;
    }
    let req = SpawnRequest {
        fixture_mode: "opencode".to_string(),
        idempotency_key: attempt.command_id.clone(),
        prompt: Some(attempt.prompt.clone()),
        model: None, // default OpenCode model only (no override, no paid fallback)
        native_session_id: if attempt.native_session_id.is_empty() {
            None
        } else {
            Some(attempt.native_session_id.clone())
        },
        workdir: Some(workdir_name.to_string()),
        resources: Some(json!({
            "policy_revision": reserved.policy_revision,
            "cpu_milli": reserved.amounts.cpu_milli,
            "memory_bytes": reserved.amounts.memory_bytes,
            "pids": reserved.amounts.pids,
        })),
    };
    let payload = spawn_payload(&req);
    continuity_api::take(state, &session.sid, "before_dispatch").await;
    let (status, Json(body)) = send_spawn(state, principal, &attempt.command_id, payload).await;
    let accepted = status == StatusCode::CREATED || status == StatusCode::OK;
    let executor_sid = str_of(&body, "session_id");
    let code = str_of(&body, "error_code");
    // Nothing was sent by this call. It goes back to its place in the queue, unless somebody else sent
    // it after all; then the watcher settles it from the Executor ledger.
    if ["EXECUTOR_UNREACHABLE", "COMMAND_ALREADY_SENT", "NOT_SENT"].contains(&code) {
        if let Ok(true) = journal.requeue_unsent(&attempt.attempt_id).await {
            return Ok(());
        }
        watch();
        return match code {
            "NOT_SENT" => Err((status, Json(body["cause"].clone()))),
            _ => Ok(()),
        };
    }
    if accepted && !executor_sid.is_empty() {
        let bound = journal
            .attempt_mark_dispatched(
                &attempt.attempt_id,
                executor_sid,
                body.get("spawn_count")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0),
                body.get("ledger_epoch")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0),
                str_of(&body, "spawn_instance_id"),
            )
            .await;
        // The process exists whether or not that write succeeded.
        watch();
        return bound.map_err(|m| {
            eprintln!(
                "[agent-hq-server] {} is running but its acknowledgement was not stored: {m}",
                attempt.attempt_id
            );
            unstored(&m)
        });
    }
    if !accepted && TRANSIENT_REFUSALS.contains(&code) {
        let tried = journal.queue_entry(&attempt.attempt_id).await;
        if let Ok(Some(entry)) = tried {
            let until = agent_hq_backend::events::now_ms() as i64
                + queue_api::backoff_ms(state, entry.tries);
            if let Ok(true) = journal
                .requeue_refused(&attempt.attempt_id, code, until)
                .await
            {
                return Ok(());
            }
        }
    }
    if !accepted && NEVER_SPAWNED_CODES.contains(&code) {
        let exit = json!({"error": body.get("error"), "error_code": code, "dispatch": "rejected"});
        let by = str_of(&body, "executor_instance_id");
        let settled = settle_refusal(&journal, attempt, code, by, &exit).await;
        if let Err(m) = settled {
            eprintln!(
                "[agent-hq-server] {}: refusal not stored: {m}",
                attempt.attempt_id
            );
            watch();
        }
        attention_api::settle(state, &session.sid).await;
        return Err((status, Json(body)));
    }
    // Delivery uncertain, or an error that does not prove the process was never created (e.g. a
    // ledger error after the spawn): UNKNOWN, reconcile by command id; never resend.
    let stored = journal
        .attempt_update(
            &attempt.attempt_id,
            AttemptPhase::Unknown,
            "",
            0,
            "",
            false,
            "",
            "",
            None,
        )
        .await;
    watch();
    if accepted || code == "COMMAND_UNCERTAIN" || code == "ACK_LOST" {
        return stored.map_err(|m| unstored(&m));
    }
    Err((status, Json(body)))
}

/// What decides whether there is room for one more execution. Two accounts count: that of the Executor
/// (what runs on the host and what the host has left; it looks again when the instruction arrives),
/// and that of the registry (what was given to attempts that are still open). The second also holds
/// when the Executor and its ledger are both gone.
pub(super) struct Room {
    measured: Arc<Report>,
    executor_instance_id: String,
}

impl Room {
    /// Ask the Executor now. `Err`: it starts nothing at the moment, whatever the registry says.
    pub(super) async fn now(state: &AppState) -> Result<Self, Vec<Reason>> {
        let closed = |code, resource| {
            Err(vec![Reason {
                code,
                resource,
                needed: None,
                available: None,
            }])
        };
        let Ok(answer) = super::ping_executor(state, true).await else {
            return closed("EXECUTOR_UNAVAILABLE", "executor");
        };
        if answer["closing"] == true {
            return closed("EXECUTOR_CLOSING", "executor");
        }
        let by = &answer["native_busy"];
        if by.is_object() {
            let code = match by["owner"].as_str() {
                Some("this_executor") => SLOT_EXHAUSTED,
                _ => UNRESOLVED_EXECUTION,
            };
            return Err(vec![Reason {
                code,
                resource: "slot",
                needed: Some(1),
                available: Some(0),
            }]);
        }
        let seen = super::executor_seen(state);
        match seen.resources {
            Some((_, measured)) => Ok(Self {
                measured,
                executor_instance_id: seen.instance_id,
            }),
            None => closed("EXECUTOR_UNAVAILABLE", "executor"),
        }
    }

    /// Decide next to what is held, and cut the share. Looks only; the registry asks again whenever
    /// somebody else was admitted meanwhile.
    pub(super) fn admit(&self, open: &[Holder]) -> Result<Reservation, Vec<Reason>> {
        let policy = &self.measured.policy;
        let share = policy.share().unwrap_or_default();
        let reasons = decide(&self.measured, &held_by(open, share));
        if !reasons.is_empty() {
            return Err(reasons);
        }
        Ok(Reservation {
            amounts: share,
            policy_revision: policy.revision.clone(),
            executor_instance_id: self.executor_instance_id.clone(),
        })
    }
}

/// Everything open attempts hold. One that is proven to have left nothing on the host holds nothing;
/// one from before reservations were recorded counts with `usual`.
fn held_by(open: &[Holder], usual: Amounts) -> Held {
    let mut h = Held::default();
    for a in open.iter().filter(|a| !slot_free(&a.attempt_id)) {
        h.slots += 1;
        h.unresolved += u64::from(a.is_unresolved());
        let given = |recorded: i64, usual: u64| match u64::try_from(recorded) {
            Ok(n) if n > 0 => n,
            _ => usual,
        };
        let share = Amounts {
            cpu_milli: given(a.res_cpu_milli, usual.cpu_milli),
            memory_bytes: given(a.res_memory_bytes, usual.memory_bytes),
            pids: given(a.res_pids, usual.pids),
        };
        let usage = &observed_of(&a.attempt_id)["resources"];
        let used = |key: &str, most: u64| usage[key].as_u64().unwrap_or(0).min(most);
        h.amounts.cpu_milli += share.cpu_milli;
        h.amounts.memory_bytes += share.memory_bytes;
        h.amounts.pids += share.pids;
        h.used.memory_bytes += used("memory_bytes", share.memory_bytes);
        h.used.pids += used("pids", share.pids);
    }
    h
}

/// Whether an Executor that has the attempt on its ledger found nothing left of it. That gives the
/// slot back, not the session.
pub(super) fn slot_free(attempt_id: &str) -> bool {
    observed_of(attempt_id)["slot_free"] == true
}

/// Before somebody waits because of other executions: the last answer about them may be old. True
/// when that changed something. Never more than a few questions.
pub(super) async fn holders_changed(state: &AppState) -> bool {
    let Ok(journal) = journal_of(state) else {
        return false;
    };
    let mut changed = false;
    for a in journal
        .list_open_attempts()
        .await
        .unwrap_or_default()
        .iter()
        .take(8)
    {
        if slot_free(&a.attempt_id) {
            continue;
        }
        let now = reconcile_attempt(state, &a.sid, a.attempt_no).await;
        let ended = matches!(now, Ok(Recon::Terminal | Recon::Gone));
        let lost = matches!(now, Ok(Recon::Unresolved))
            && !matches!(
                a.attempt_phase(),
                AttemptPhase::Unknown | AttemptPhase::CancelUnverified
            );
        changed |= ended || lost || slot_free(&a.attempt_id);
    }
    changed
}

/// What an execution uses, by its id at the Executor.
fn usage_cache() -> &'static Mutex<std::collections::HashMap<String, Value>> {
    static U: OnceLock<Mutex<std::collections::HashMap<String, Value>>> = OnceLock::new();
    U.get_or_init(Default::default)
}

fn usage_of(executor_sid: &str) -> Value {
    let map = usage_cache().lock().expect("usage cache poisoned");
    map.get(executor_sid).cloned().unwrap_or(Value::Null)
}

fn set_usage(executor_sid: &str, usage: &Value) {
    let mut map = usage_cache().lock().expect("usage cache poisoned");
    if usage.is_object() {
        map.insert(executor_sid.to_string(), usage.clone());
    } else {
        map.remove(executor_sid);
    }
}

/// A measurement that nobody renewed is not the present.
fn age_of(measured_ms: Option<u64>) -> &'static str {
    match measured_ms {
        None => "unknown",
        Some(t) if agent_hq_backend::events::now_ms().saturating_sub(t) <= STALE_AFTER_MS => {
            "fresh"
        }
        Some(_) => "stale",
    }
}

const STALE_AFTER_MS: u64 = 20_000;

/// What one attempt was given and what it uses. Two different things.
pub(super) fn attempt_resources(a: &AttemptOut) -> Value {
    let recorded = !a.res_policy_rev.is_empty();
    let report: Value = serde_json::from_str(&a.report_json).unwrap_or(Value::Null);
    let live = usage_of(&a.executor_session_id);
    let usage = if is_terminal(a) || live.is_null() {
        report["resources"].clone()
    } else {
        live
    };
    json!({
        "reservation": {
            "state": match () {
                _ if a.attempt_phase() == AttemptPhase::Queued => "none",
                _ if !recorded => "not_recorded",
                _ if is_terminal(a) => "released",
                _ if slot_free(&a.attempt_id) => "released_without_end",
                _ => "held",
            },
            "amounts": recorded.then(|| json!({
                "cpu_milli": a.res_cpu_milli,
                "memory_bytes": a.res_memory_bytes,
                "pids": a.res_pids,
            })),
            "policy_revision": recorded.then_some(&a.res_policy_rev),
            "executor_instance_id": recorded.then_some(&a.res_instance_id),
        },
        "freshness": if is_terminal(a) {
            "final"
        } else {
            age_of(usage["measured_ms"].as_u64())
        },
        "usage": usage,
    })
}

/// `GET /resources`: what this host has, what executions may have, what is given and what is used.
/// Only the caller's own sessions are named.
pub async fn get_resources(State(state): State<AppState>, headers: HeaderMap) -> ApiResult {
    let principal = match authenticate(&state, &headers, false).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let journal = match journal_of(&state) {
        Ok(j) => j.clone(),
        Err(e) => return e,
    };
    let seen = super::executor_seen(&state);
    let recent = |t: std::time::Instant| t.elapsed() < std::time::Duration::from_secs(2);
    // Waiting for one that hangs is the heartbeat's work; one that is not there says so at once.
    if seen.link != Link::Unresponsive && !seen.resources.as_ref().is_some_and(|(t, _)| recent(*t))
    {
        let _ = super::ping_executor(&state, true).await;
    }
    let seen = super::executor_seen(&state);
    let open = match journal.list_open_attempts().await {
        Ok(open) => open,
        Err(m) => return journal_failure(m),
    };
    let mine: HashSet<String> = match journal.list_held_sessions(&principal).await {
        Ok(all) => all.into_iter().map(|s| s.sid).collect(),
        Err(m) => return journal_failure(m),
    };
    // The caller's own: how much another account has waiting is theirs to know.
    let waiting = match journal.waiting().await {
        Ok(w) => w.iter().filter(|e| e.principal == principal).count(),
        Err(m) => return journal_failure(m),
    };
    let holders: Vec<Holder> = open.iter().map(Holder::from).collect();
    let report = seen.resources.map(|(_, r)| r);
    let usual = report.as_ref().and_then(|r| r.policy.share());
    // What the host has room for is decided by everything; what is told is the caller's own, and
    // only that something else runs too, not how much.
    let all = held_by(&holders, usual.unwrap_or_default());
    let own: Vec<Holder> = open
        .iter()
        .filter(|a| mine.contains(&a.sid))
        .map(Holder::from)
        .collect();
    let held = held_by(&own, usual.unwrap_or_default());
    let sum = |key: &str| -> Option<u64> {
        let all: Vec<_> = open
            .iter()
            .filter(|a| mine.contains(&a.sid) && !slot_free(&a.attempt_id))
            .map(|a| usage_of(&a.executor_session_id)[key].as_u64())
            .collect();
        // One that is not measured makes the sum unknown.
        all.into_iter().sum()
    };
    let slots = match seen.slots {
        Slots::Limited(n) => json!(n),
        Slots::Unlimited => Value::Null,
    };
    let link = seen.link;
    let age = age_of(report.as_ref().map(|r| r.measured_ms));
    let reasons = report.as_ref().map(|r| decide(r, &all));
    (
        StatusCode::OK,
        Json(json!({
            "executor": link.as_str(),
            "measured_ms": report.as_ref().map(|r| r.measured_ms),
            "freshness": if link == Link::Responsive || age == "unknown" { age } else { "stale" },
            "capacity": report.as_ref().map(|r| &r.capacity),
            "cpu_used_milli": report.as_ref().and_then(|r| r.cpu_used_milli),
            "policy": report.as_ref().map(|r| &r.policy),
            "enforcement": report.as_ref().map(|r| json!({
                "state": if r.enforceable { "enforced" } else { "not_enforced" },
                "missing": r.enforcement_missing,
            })),
            "containment": report.as_ref().map(|r| &r.containment),
            "slots": {
                "limit": slots,
                "held": held.slots,
                "unresolved": held.unresolved,
                "elsewhere": all.slots > held.slots,
            },
            "reserved": held.amounts,
            "queue": {"waiting": waiting, "paused": state.queue_paused},
            "used_by_executions": {
                "cpu_milli": sum("cpu_milli"),
                "memory_bytes": sum("memory_bytes"),
                "pids": sum("pids"),
            },
            "admission": reasons.map(|r| json!({
                "decision": if r.is_empty() { "admitted" } else { "refused" },
                "reasons": queue_api::told(json!(r)),
            })),
            "executions": open.iter().filter(|a| mine.contains(&a.sid)).map(|a| json!({
                "session_id": a.sid,
                "attempt_id": a.attempt_id,
                "phase": a.phase,
                "resources": attempt_resources(a),
            })).collect::<Vec<_>>(),
        })),
    )
}

/// The command was sent and what came of it could not be stored. Never a 4xx: those say that nothing
/// happened, and the browser would give the next try a new id (E04.06 N2).
fn unstored(e: &RegistryError) -> ApiResult {
    let m = format!("the instruction was sent, but its result could not be stored: {e}");
    err(StatusCode::BAD_GATEWAY, "COMMAND_UNCERTAIN", &m)
}

/// End an attempt for which no process was ever created, with the refusal that proves it.
async fn settle_refusal(
    journal: &agent_hq_backend::journal::Journal,
    attempt: &AttemptOut,
    code: &str,
    instance_id: &str,
    exit: &Value,
) -> Result<(), RegistryError> {
    let ev = TerminalEvidence {
        source: EvidenceSource::DispatchRejected,
        command_id: attempt.command_id.clone(),
        executor_session_id: String::new(),
        executor_instance_id: instance_id.to_string(),
        reason: code.to_string(),
        exit: None,
        report: None,
    };
    journal
        .attempt_update(
            &attempt.attempt_id,
            AttemptPhase::Failed,
            "",
            0,
            "",
            false,
            &exit.to_string(),
            "",
            Some(&ev),
        )
        .await
}

pub(super) fn workspace_withdrawn() -> ApiResult {
    err(
        StatusCode::FORBIDDEN,
        "FORBIDDEN",
        "the workspace of this session is no longer yours",
    )
}

pub(super) async fn load_owned_session(
    state: &AppState,
    principal: &str,
    sid: &str,
) -> Result<AgentSessionOut, ApiResult> {
    let journal = journal_of(state)?;
    match journal.get_agent_session(sid).await {
        Ok(Some(s)) if s.owner_principal == principal => {
            match journal.workspace_taken(principal, &s.workspace_id).await {
                Ok(false) => Ok(s),
                Ok(true) => Err(workspace_withdrawn()),
                Err(m) => Err(journal_failure(m)),
            }
        }
        Ok(Some(_)) => Err(err(
            StatusCode::FORBIDDEN,
            "FORBIDDEN",
            "session owned by another principal",
        )),
        Ok(None) => Err(err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown session")),
        Err(m) => Err(journal_failure(m)),
    }
}

async fn full_view(state: &AppState, sid: &str) -> Result<Value, ApiResult> {
    let journal = journal_of(state)?;
    // One reading of everything (R3-04): two answers never mix two states of the registry.
    let rows = journal
        .load_view(sid)
        .await
        .map_err(journal_failure)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown session"))?;
    let (s, attempts) = (&rows.session, &rows.attempts);
    let mut v = session_view(s, attempts);
    // A claim blocks a new execution even when no attempt of the session accounts for it.
    if rows.claim.is_some() {
        v["identity"]["new_execution_blocked"] = json!(true);
    }
    // Contradictory legacy data the registry refused to guess about stays visible.
    if !rows.diagnostics.is_empty() {
        v["diagnostics"] = Value::Array(
            rows.diagnostics
                .iter()
                .map(|d| json!({"attempt_id": d.attempt_id, "code": d.code, "detail": d.detail, "created_ms": d.created_ms}))
                .collect(),
        );
    }
    if let Some(d) = v.get_mut("diagnostics") {
        redact::value(d);
    }
    v["lifecycle"] = lifecycle_of(state, s, attempts, &v);
    v["activity"] = activity_of(attempts.last(), &v["lifecycle"]);
    if let Some(last) = attempts.last() {
        let (queue, writer) = place_in_line(&rows, &last.attempt_id);
        v["queue"] = queue;
        v["workspace_reservation"] = writer;
    }
    v["resources"] = attempts
        .iter()
        .find(|a| !is_terminal(a))
        .or(attempts.last())
        .map_or(Value::Null, attempt_resources);
    v["command"] = rows.commands.last().map_or(Value::Null, |c| {
        json!({"command_id": c.command_id, "type": c.command_type, "state": c.state,
               "reason": c.reason, "attempt_id": c.attempt_id, "target": c.target})
    });
    v["attention"] = rows
        .attention
        .iter()
        .filter(|i| agent_hq_backend::attention::is_active(&i.state))
        .map(|i| {
            json!({"id": i.attention_id, "kind": i.kind, "state": i.state,
                        "reason": redact::text(&i.reason), "attempt_id": i.attempt_id})
        })
        .collect();
    Ok(v)
}

/// The queue entry of an attempt, with its place among everything that waits, and its hold on the
/// workspace. Null = there is none (an attempt from before E04.03).
fn place_in_line(rows: &SessionRows, attempt_id: &str) -> (Value, Value) {
    let entry = rows.queue.iter().find(|e| e.attempt_id == attempt_id);
    let position = rows
        .waiting
        .iter()
        .find(|e| e.attempt_id == attempt_id)
        .map(|e| queue_api::own_position(&rows.waiting, e));
    let writer = rows.writers.iter().find(|w| w.attempt_id == attempt_id);
    (
        entry.map_or(Value::Null, |e| queue_api::queue_view(e, position)),
        writer.map_or(Value::Null, queue_api::writer_view),
    )
}

/// The runtime of the attempt the session speaks for, as far as it is known (`liveness`).
/// E05.03: what the runtime last showed it was doing. Only while it can be asked: an old answer
/// says nothing about now.
pub(super) fn activity_of(attempt: Option<&AttemptOut>, lifecycle: &Value) -> Value {
    let live = lifecycle["executor"]["state"] == "responsive"
        && matches!(
            lifecycle["runtime_state"].as_str(),
            Some("running" | "waiting_permission")
        );
    attempt
        .filter(|a| live && !is_terminal(a))
        .map_or(Value::Null, |a| {
            observed_of(&a.attempt_id)["activity"].clone()
        })
}

pub(super) fn lifecycle_of(
    state: &AppState,
    s: &AgentSessionOut,
    attempts: &[AttemptOut],
    view: &Value,
) -> Value {
    let open = attempts.iter().find(|a| !is_terminal(a));
    let Some(a) = open.or(attempts.last()) else {
        return Value::Null;
    };
    let parsed = |text: &str| serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
    let (report, exit) = (parsed(&a.report_json), parsed(&a.exit_json));
    // `{terminal_evidence}` alone is not a report of the Executor.
    let report = if report["status"].is_string() {
        report
    } else {
        Value::Null
    };
    let mut seen = lifecycle(
        &Facts {
            phase: a.attempt_phase(),
            executor_session_id: &a.executor_session_id,
            bound_instance_id: &a.executor_instance_id,
            native_known: !s.native_session_id.is_empty(),
            report: &report,
            exit: &exit,
            disturbance: &parsed(&a.disturbance_json),
            observed: &observed_of(&a.attempt_id),
            pending_permissions: pending_of(&s.sid).len(),
            blocked: view["identity"]["new_execution_blocked"] == true,
        },
        &super::executor_seen(state),
        view["freshness"].as_str().unwrap_or("unknown"),
    );
    // It repeats words of the runtime about a failure.
    redact::value(&mut seen);
    seen
}

async fn replayed_view(state: &AppState, sid: &str) -> ApiResult {
    match full_view(state, sid).await {
        Ok(mut v) => {
            v["replayed"] = json!(true);
            (StatusCode::OK, Json(v))
        }
        Err(e) => e,
    }
}

/// Answer to a registration whose `client_request_id` this principal already used (R2C F6). Only
/// the very same request gets the session; the refusals never dispatch anything.
async fn earlier_answer(state: &AppState, principal: &str, earlier: RegisterOutcome) -> ApiResult {
    // E05.5.1.1: repeating the request tells nothing the session itself would not be told.
    let sid = match &earlier {
        RegisterOutcome::Replayed(session) => Some(&session.sid),
        RegisterOutcome::NotComparable { sid, .. } => Some(sid),
        _ => None,
    };
    if let Some(sid) = sid {
        if let Err(refused) = load_owned_session(state, principal, sid).await {
            return refused;
        }
    }
    match earlier {
        RegisterOutcome::Replayed(session) => replayed_view(state, &session.sid).await,
        RegisterOutcome::NotComparable { sid, why } => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!(
                    "client_request_id was used by an older session and it cannot be verified \
                     that this is the same request: {why}; open that session or use a new id"
                ),
                "error_code": "REQUEST_NOT_COMPARABLE",
                "session_id": sid,
            })),
        ),
        RegisterOutcome::RequestIdReused | RegisterOutcome::Created => request_id_reused(),
    }
}

fn request_id_reused() -> ApiResult {
    err(
        StatusCode::CONFLICT,
        "REQUEST_ID_REUSED",
        "client_request_id already used for a different request",
    )
}

/// The answer to an instruction that was just queued: 201 when it was let go at once, 202 while it
/// waits. Its own refusal by the Executor is told as such; the settled attempt stays.
async fn answer_queued(state: &AppState, sid: &str, attempt_id: &str) -> ApiResult {
    continuity_api::take(state, sid, "accepted").await;
    if let Some(refusal) = queue_api::pass_for(state, attempt_id).await {
        return refusal;
    }
    match full_view(state, sid).await {
        Ok(v) if v["queue"]["state"] == "WAITING" => (StatusCode::ACCEPTED, Json(v)),
        Ok(v) => (StatusCode::CREATED, Json(v)),
        Err(e) => e,
    }
}

/// What one execution is given under the policy known now. For showing; it is cut anew when the
/// instruction is let go.
fn usual_need(state: &AppState) -> Enqueue {
    let known = super::executor_seen(state).resources;
    Enqueue {
        priority: 0,
        need: known
            .and_then(|(_, r)| r.policy.share())
            .unwrap_or_default(),
    }
}

/// Look at the queue for a repeated request whose instruction was not sent yet: it stands there under
/// its one command id, so repeating the request never adds a second one.
async fn look_again(state: &AppState, attempt: &AttemptOut) {
    if !is_terminal(attempt) && attempt.executor_session_id.is_empty() {
        let _ = queue_api::pass_for(state, &attempt.attempt_id).await;
    }
}

pub async fn create_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateSessionRequest>,
) -> ApiResult {
    detached(create_session_now(state, headers, req)).await
}

pub(super) async fn create_session_now(
    state: AppState,
    headers: HeaderMap,
    req: CreateSessionRequest,
) -> ApiResult {
    let principal = match authenticate(&state, &headers, true).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let journal = match journal_of(&state) {
        Ok(j) => j.clone(),
        Err(e) => return e,
    };
    if !valid_request_id(&req.client_request_id) {
        return err(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST_ID",
            "client_request_id must be 8-64 chars [A-Za-z0-9_-]",
        );
    }
    let prompt = match clean_prompt(&req.prompt) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let task = req.task.as_ref();
    let scope = task_text(task.and_then(|t| t.scope.as_deref()));
    let acceptance = task_text(task.and_then(|t| t.acceptance.as_deref()));
    let payload = RequestPayload {
        workspace_id: &req.workspace_id,
        prompt: &prompt,
        scope,
        acceptance,
    };
    // Replay of the same request: return the recorded session; re-drive a never-dispatched
    // attempt with the SAME command id (idempotent), never a new one.
    match journal
        .earlier_registration(&principal, &req.client_request_id, &payload)
        .await
    {
        Ok(None) => {}
        Ok(Some(earlier)) => {
            if let RegisterOutcome::Replayed(session) = &earlier {
                let crid = &req.client_request_id;
                if let Ok(Some(first)) = journal.find_attempt_by_request(&session.sid, crid).await {
                    look_again(&state, &first).await;
                }
            }
            return earlier_answer(&state, &principal, earlier).await;
        }
        Err(m) => return journal_failure(m),
    }
    let workspace = match journal.get_workspace(&req.workspace_id).await {
        Ok(Some(w)) => w,
        Ok(None) => return err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown workspace_id"),
        Err(m) => return journal_failure(m),
    };
    if workspace.owner_principal != principal {
        return err(
            StatusCode::FORBIDDEN,
            "FORBIDDEN",
            "workspace owned by another principal",
        );
    }
    // A workspace that cannot be used is refused now; one that is only taken is waited for.
    if let Err(e) = resolve_workspace_dir(&state, &workspace.canonical_path) {
        return e;
    }
    let sid = format!("ses-{}", random_hex(10));
    let title: String = prompt.chars().take(60).collect();
    let attempt_id = format!("{sid}-a1");
    let command_id = format!("hq-{sid}-a1");
    // E03.07 work context (objective = the prompt) and the E04.01 profile identity are part of
    // the registration itself: the session, its first attempt and its active-attempt claim are
    // committed in one transaction, so a crash can never leave a session without an attempt.
    let profile_revision = journal
        .get_profile(&principal)
        .await
        .ok()
        .flatten()
        .map(|p| p.revision);
    let ctx = json!({
        "owner": principal,
        "workspace": {"id": req.workspace_id, "name": workspace.name},
        "objective": prompt,
        "scope": scope.map(clip),
        "acceptance": acceptance.map(clip),
        "task_revision": 1,
        "agent_profile": {"principal": principal, "revision": profile_revision},
        "created_ms": agent_hq_backend::events::now_ms(),
    })
    .to_string();
    let new = NewSession {
        sid: &sid,
        owner: &principal,
        client_request_id: &req.client_request_id,
        workspace_id: &req.workspace_id,
        workspace_name: &workspace.name,
        title: &title,
        prompt: &prompt,
        attempt_id: &attempt_id,
        command_id: &command_id,
        work_context_json: &ctx,
        scope,
        acceptance,
        profile_principal: &principal,
        profile_revision: profile_revision.unwrap_or(0),
    };
    match journal
        .register_session_queued(&new, &usual_need(&state))
        .await
    {
        Ok(RegisterOutcome::Created) => answer_queued(&state, &sid, &attempt_id).await,
        // A concurrent request with this id won: answer from it, dispatch nothing here.
        Ok(earlier) => earlier_answer(&state, &principal, earlier).await,
        Err(m) => registry_failure(&m),
    }
}

/// Answer to a follow-up whose `client_request_id` this session already used, or `None` when it is
/// new. A follow-up is identified by its session and prompt; it is re-driven only if it was never
/// dispatched (same command id).
async fn replay_followup(
    state: &AppState,
    session: &AgentSessionOut,
    client_request_id: &str,
    prompt: &str,
) -> Option<ApiResult> {
    let journal = match journal_of(state) {
        Ok(j) => j,
        Err(e) => return Some(e),
    };
    let existing = match journal
        .find_attempt_by_request(&session.sid, client_request_id)
        .await
    {
        Ok(Some(found)) => found,
        // A stop of this session may have used the id.
        Ok(None) => match journal.session_commands(&session.sid).await {
            Ok(all) if all.iter().any(|c| c.request_id == client_request_id) => {
                return Some(request_id_reused())
            }
            Ok(_) => match cancelled_in_queue(journal, &session.sid, client_request_id).await {
                Ok(None) => return None,
                Ok(Some(_)) => return Some(request_id_reused()),
                Err(m) => return Some(journal_failure(m)),
            },
            Err(m) => return Some(journal_failure(m)),
        },
        Err(m) => return Some(journal_failure(m)),
    };
    if existing.prompt != prompt {
        return Some(request_id_reused());
    }
    look_again(state, &existing).await;
    Some(replayed_view(state, &session.sid).await)
}

/// The attempt that request `id` took out of the queue, if it did.
async fn cancelled_in_queue(
    journal: &agent_hq_backend::journal::Journal,
    sid: &str,
    id: &str,
) -> Result<Option<String>, DbError> {
    let all = journal.session_queue(sid).await?;
    Ok(all
        .into_iter()
        .find(|e| !id.is_empty() && e.cancel_request_id == id)
        .map(|e| e.attempt_id))
}

async fn followup_dir(state: &AppState, session: &AgentSessionOut) -> Result<String, ApiResult> {
    match journal_of(state)?
        .get_workspace(&session.workspace_id)
        .await
    {
        Ok(Some(w)) => resolve_workspace_dir(state, &w.canonical_path),
        Err(m) => Err(journal_failure(m)),
        Ok(None) => Err(err(
            StatusCode::CONFLICT,
            "WORKSPACE_GONE",
            "workspace registration no longer exists",
        )),
    }
}

pub async fn post_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
    Json(req): Json<MessageRequest>,
) -> ApiResult {
    detached(post_message_now(state, headers, sid, req)).await
}

async fn post_message_now(
    state: AppState,
    headers: HeaderMap,
    sid: String,
    req: MessageRequest,
) -> ApiResult {
    let principal = match authenticate(&state, &headers, true).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let journal = match journal_of(&state) {
        Ok(j) => j.clone(),
        Err(e) => return e,
    };
    if !valid_request_id(&req.client_request_id) {
        return err(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST_ID",
            "client_request_id must be 8-64 chars [A-Za-z0-9_-]",
        );
    }
    let prompt = match clean_prompt(&req.prompt) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let session = match load_owned_session(&state, &principal, &sid).await {
        Ok(s) => s,
        Err(e) => return e,
    };
    let id = &req.client_request_id;
    let replay = || replay_followup(&state, &session, id, &prompt);
    // Before any check that may have changed since: an instruction that was carried out is reported
    // as such, also when its workspace has gone in the meantime (N3).
    if let Some(answer) = replay().await {
        return answer;
    }
    // Widens the moment in which a twin of this request can create the instruction.
    #[cfg(debug_assertions)]
    if let Some(ms) = std::env::var("AHQ_TEST_PAUSE_AFTER_REPLAY_CHECK_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
    }
    if let Err(e) = followup_dir(&state, &session).await {
        return e;
    }
    let attempts = match journal.list_attempts(&sid).await {
        Ok(a) => a,
        Err(m) => return journal_failure(m),
    };
    let Some(last) = attempts.last() else {
        return err(StatusCode::CONFLICT, "NO_ATTEMPT", "session has no attempt");
    };
    // Make sure "terminal" is evidence-based, not stale.
    if !is_terminal(last) {
        let _ = reconcile_attempt(&state, &sid, last.attempt_no).await;
    }
    let attempts = journal.list_attempts(&sid).await.unwrap_or(attempts);
    let last = attempts.last().cloned().expect("non-empty");
    if req
        .attempt_id
        .as_ref()
        .is_some_and(|a| *a != last.attempt_id)
    {
        // Another request with this id may have opened the newer attempt just now.
        return match replay().await {
            Some(answer) => answer,
            None => stale_command(),
        };
    }
    if !is_terminal(&last) {
        // What is in the way may be this very instruction, opened by a twin of this request.
        if let Some(answer) = replay().await {
            return answer;
        }
        return match last.attempt_phase() {
            AttemptPhase::CancelUnverified | AttemptPhase::Unknown => err(
                StatusCode::CONFLICT,
                "ATTEMPT_UNRESOLVED",
                "the previous instruction is unresolved (stop or outcome not verified); \
                 a new instruction is blocked until it is verified",
            ),
            AttemptPhase::Queued => err(
                StatusCode::CONFLICT,
                "ATTEMPT_QUEUED",
                "the previous instruction still waits for its turn",
            ),
            _ => err(
                StatusCode::CONFLICT,
                "ATTEMPT_RUNNING",
                "the previous instruction is still running",
            ),
        };
    }
    let session = match journal.get_agent_session(&sid).await {
        Ok(Some(s)) => s,
        Ok(None) => return vanished("session"),
        Err(m) => return journal_failure(m),
    };
    if session.native_session_id.is_empty() {
        return err(
            StatusCode::CONFLICT,
            "NATIVE_SESSION_UNKNOWN",
            "no native OpenCode session id was observed for this session; resume is refused",
        );
    }
    let no = last.attempt_no + 1;
    let attempt_id = format!("{sid}-a{no}");
    let command_id = format!("hq-{sid}-a{no}");
    // The active-attempt claim and the attempt row are created in one transaction: of N
    // concurrent follow-ups exactly one opens an attempt, the others are refused here, before
    // anything reaches the Executor.
    let new = NewAttempt {
        attempt_id: &attempt_id,
        sid: &sid,
        attempt_no: no,
        command_id: &command_id,
        client_request_id: &req.client_request_id,
        prompt: &prompt,
        native_session_id: &session.native_session_id,
    };
    match journal.open_attempt_queued(&new, &usual_need(&state)).await {
        Ok(OpenOutcome::Opened) => answer_queued(&state, &sid, &attempt_id).await,
        Ok(OpenOutcome::ActiveAttempt) => err(
            StatusCode::CONFLICT,
            "ATTEMPT_RUNNING",
            "another instruction is still running for this session",
        ),
        Ok(OpenOutcome::Unresolved) => err(
            StatusCode::CONFLICT,
            "ATTEMPT_UNRESOLVED",
            "an earlier instruction is unresolved, or the session's history is contradictory \
                 (see diagnostics); a new instruction is blocked until it is verified",
        ),
        Ok(OpenOutcome::NumberMismatch { .. }) => {
            // Another instruction was opened AND finished since the attempts were read.
            err(
                StatusCode::CONFLICT,
                "REGISTRY_CONFLICT",
                "the session changed while this instruction was being opened; send it again",
            )
        }
        // The same request arrived twice at once and the other one opened the attempt.
        Ok(OpenOutcome::DuplicateRequest) => match replay().await {
            Some(answer) => answer,
            None => vanished("attempt"),
        },
        Err(m) => registry_failure(&m),
    }
}

/// The summaries of the caller's sessions, without transcripts. `limit` and `before` (the `next` of
/// the page before) cut the list; `counts` are always over all sessions.
pub async fn list_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult {
    let principal = match authenticate(&state, &headers, false).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let bad = || err(StatusCode::BAD_REQUEST, "INVALID_PAGE", "no such page");
    let before = match query.get("before") {
        None => None,
        Some(cursor) => match cursor
            .split_once(':')
            .and_then(|(ms, sid)| Some((ms.parse().ok()?, sid.to_string())))
        {
            Some(parsed) => Some(parsed),
            None => return bad(),
        },
    };
    let which = match query.get("limit").map(|l| l.parse::<usize>()) {
        None if before.is_none() => Which::All,
        None => Which::Page {
            limit: app_stream::WINDOW,
            before,
        },
        Some(Ok(limit)) if (1..=500).contains(&limit) => Which::Page { limit, before },
        Some(_) => return bad(),
    };
    match app_stream::project(&state, &principal, which).await {
        Ok(p) => (
            StatusCode::OK,
            Json(json!({"sessions": p.sessions, "next": p.next, "counts": p.counts})),
        ),
        Err(e) => e,
    }
}

pub async fn get_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> ApiResult {
    let principal = match authenticate(&state, &headers, false).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    if let Err(e) = load_owned_session(&state, &principal, &sid).await {
        return e;
    }
    // Refresh from the Executor so a reload never shows stale "running".
    // Not while the Executor is known not to answer: the watcher keeps trying, the reader would
    // only wait.
    let silent = matches!(
        super::executor_seen(&state).link,
        Link::Unresponsive | Link::Disconnected
    );
    if let Ok(journal) = journal_of(&state) {
        if let Ok(attempts) = journal.list_attempts(&sid).await {
            if let Some(last) = attempts.last() {
                if !is_terminal(last) && !silent {
                    let _ = reconcile_attempt(&state, &sid, last.attempt_no).await;
                }
            }
        }
    }
    match view_with_pending(&state, &sid).await {
        Ok(mut v) => {
            // E05 batch 2.1: the number the list gives it, so that a session read on its own keeps
            // its name. Without it the browser shows a tag instead, so a failure here is not one.
            if let Ok(journal) = journal_of(&state) {
                if let Ok(all) = journal.list_held_sessions(&principal).await {
                    if let Some(i) = all.iter().position(|s| s.sid == sid) {
                        v["ordinal"] = json!(all.len() - i);
                    }
                }
            }
            (StatusCode::OK, Json(v))
        }
        Err(e) => e,
    }
}

/// The session with the permission requests that wait for a human. Each names the attempt it
/// belongs to, so an answer can say what it is an answer to.
async fn view_with_pending(state: &AppState, sid: &str) -> Result<Value, ApiResult> {
    let mut v = full_view(state, sid).await?;
    let attempt = v["identity"]["active_attempt_id"].clone();
    let mut pending = pending_of(sid);
    for p in &mut pending {
        if p.is_object() {
            p["attempt_id"] = attempt.clone();
        }
    }
    v["pending_permissions"] = Value::Array(pending);
    redact::value(&mut v["pending_permissions"]);
    Ok(v)
}

/// Whether an instruction a browser sent and got no answer for was taken in (E0403-R2). Only the
/// caller's own ids are looked at.
pub async fn find_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let principal = match authenticate(&state, &headers, false).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    if !valid_request_id(&id) {
        return err(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST_ID",
            "client_request_id must be 8-64 chars [A-Za-z0-9_-]",
        );
    }
    let journal = match journal_of(&state) {
        Ok(j) => j,
        Err(e) => return e,
    };
    match journal.requests_of(&principal, &id).await {
        Ok(all) => {
            let c = all.first();
            // E05.5.1.1: what was asked in a workspace that was taken away is not told.
            if let Some(c) = c.filter(|c| !c.workspace_id.is_empty()) {
                match journal.workspace_taken(&principal, &c.workspace_id).await {
                    Ok(false) => {}
                    Ok(true) => return workspace_withdrawn(),
                    Err(m) => return journal_failure(m),
                }
            }
            (
                StatusCode::OK,
                Json(json!({
                    "found": c.is_some(),
                    "session_id": c.map(|c| &c.hq_session_id),
                    "command": c.map(command_view),
                })),
            )
        }
        Err(m) => journal_failure(m),
    }
}

/// E04.06: what was asked of this session, whether it was sent, and what came of it.
pub async fn list_commands(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> ApiResult {
    let principal = match authenticate(&state, &headers, false).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    if let Err(e) = load_owned_session(&state, &principal, &sid).await {
        return e;
    }
    let journal = match journal_of(&state) {
        Ok(j) => j,
        Err(e) => return e,
    };
    match journal.session_commands(&sid).await {
        Ok(all) => {
            let all: Vec<Value> = all.iter().map(command_view).collect();
            (StatusCode::OK, Json(json!({"commands": all})))
        }
        Err(m) => journal_failure(m),
    }
}

#[derive(Deserialize)]
pub struct PermissionReply {
    decision: String,
    /// The attempt the user saw the request in. Stated: the answer is refused for any other.
    #[serde(default)]
    attempt_id: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct StopRequest {
    /// Identifies this stop: the same id never stops twice and always gets the same result.
    #[serde(default)]
    client_request_id: Option<String>,
    #[serde(default)]
    attempt_id: Option<String>,
}

fn stale_command() -> ApiResult {
    err(
        StatusCode::CONFLICT,
        "STALE_COMMAND",
        "this is about an earlier instruction of the session; it is not applied to another one",
    )
}

/// E03.05: balasan manusia atas permintaan izin native. Hanya `once` / `reject`;
/// `always` (aturan permanen) sengaja tidak ditawarkan. Dijawab lewat InputRequest
/// Executor, jadi satu-satunya jalur ke runtime tetap Executor.
pub async fn reply_permission(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((sid, rid)): Path<(String, String)>,
    Json(req): Json<PermissionReply>,
) -> ApiResult {
    detached(reply_permission_now(state, headers, sid, rid, req)).await
}

/// The same route for an answer given from the attention list: one command per request.
pub(super) async fn reply_permission_for(
    state: AppState,
    headers: HeaderMap,
    sid: String,
    rid: String,
    decision: &str,
    attempt_id: String,
) -> ApiResult {
    let req = PermissionReply {
        decision: decision.to_string(),
        attempt_id: Some(attempt_id),
    };
    detached(reply_permission_now(state, headers, sid, rid, req)).await
}

/// One permission request gets one decision. Repeating it returns its result; another decision is
/// refused, unless it is certain that the first one had no effect. Nothing is repeated by itself: a
/// decision without effect is reported, and the user makes it again (E04.06).
async fn reply_permission_now(
    state: AppState,
    headers: HeaderMap,
    sid: String,
    rid: String,
    req: PermissionReply,
) -> ApiResult {
    let principal = match authenticate(&state, &headers, true).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let session = match load_owned_session(&state, &principal, &sid).await {
        Ok(s) => s,
        Err(e) => return e,
    };
    if !PERMISSION_DECISIONS.contains(&req.decision.as_str()) {
        return err(
            StatusCode::BAD_REQUEST,
            "INVALID_DECISION",
            "decision must be once or reject",
        );
    }
    let well_formed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if rid.is_empty() || rid.len() > 128 || !rid.chars().all(well_formed) {
        return err(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST",
            "permission request id has invalid characters",
        );
    }
    let journal = match journal_of(&state) {
        Ok(j) => j.clone(),
        Err(e) => return e,
    };
    let attempts = match journal.list_attempts(&sid).await {
        Ok(a) => a,
        Err(m) => return journal_failure(m),
    };
    let not_running = || {
        err(
            StatusCode::CONFLICT,
            "NOT_RUNNING",
            "no running instruction is waiting for a decision",
        )
    };
    let Some(last) = attempts.last().cloned() else {
        return not_running();
    };
    if req
        .attempt_id
        .as_ref()
        .is_some_and(|a| *a != last.attempt_id)
    {
        return stale_command();
    }
    let digest = permission_digest(&rid, &req.decision);
    let command = NewCommand {
        command_id: &format!("hq-{}-perm-{rid}", last.attempt_id),
        kind: CommandKind::SessionPermission,
        principal: &principal,
        request_id: "",
        hq_session_id: &sid,
        attempt_id: &last.attempt_id,
        workspace_id: &session.workspace_id,
        target: &rid,
        seq: 1,
        digest: &digest,
    };
    let running = !is_terminal(&last) && !last.executor_session_id.is_empty();
    // For an execution that is over the ledger says so itself (NOT_RUNNING).
    if running {
        if let Some(refused) =
            attention_api::refuses_answer(&journal, &sid, &last.attempt_id, &rid).await
        {
            return refused;
        }
    }
    let mut opened = journal.open_command(&command, running).await;
    if let Ok(Opened::Conflict(earlier)) = &opened {
        // The earlier decision stands in the way only if it may have been applied.
        if !earlier.command_state().is_final() {
            if let Err(e) = joined(&state, &earlier.command_id).await {
                return e;
            }
            opened = journal.open_command(&command, running).await;
        }
    }
    let c = match opened {
        Ok(Opened::New(c) | Opened::Existing(c)) => c,
        Ok(Opened::Absent) => return not_running(),
        Ok(Opened::OtherAttempt) => return stale_command(),
        Ok(Opened::RequestIdReused) => return request_id_reused(),
        Ok(Opened::Conflict(c)) => {
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "error": "another decision was already made about this permission request",
                    "error_code": "PERMISSION_ALREADY_DECIDED",
                    "command": command_view(&c),
                })),
            )
        }
        Err(e) => return registry_failure(&e),
    };
    if c.command_state() == CommandState::Accepted && running {
        let data = json!({"kind": "permission_reply", "request_id": rid, "decision": req.decision})
            .to_string();
        let message = json!({
            "type": "InputRequest",
            "session_id": last.executor_session_id,
            "payload": {"data": data},
        });
        match send_once(&state, &c.command_id, message).await {
            Sent::Answered(answer) => {
                let to = settle_by_effect(&state, &c.command_id, &Value::Null, &answer).await;
                if to == CommandState::Completed {
                    return permission_applied(&state, &sid, &rid, last.attempt_no, false).await;
                }
                if to == CommandState::Rejected {
                    let status = if answer["error_code"] == "NOT_FOUND" {
                        StatusCode::NOT_FOUND
                    } else {
                        StatusCode::BAD_GATEWAY
                    };
                    // A refusal may quote the runtime.
                    return (status, Json(super::public_view(answer)));
                }
            }
            Sent::NoAnswer(m) => {
                settle(
                    &state,
                    &c.command_id,
                    CommandState::Uncertain,
                    "NO_ANSWER",
                    &Value::Null,
                    &json!({"error": m}),
                )
                .await;
                super::commands_api::spawn_resolver(state.clone(), c.command_id.clone());
            }
            Sent::Unreachable(m) => {
                if let Some(e) = never_sent(&state, &c, &m).await {
                    return e;
                }
            }
            Sent::NotRecorded(e) => {
                // Not sent, whatever the database made of it: found out in the background.
                super::commands_api::spawn_resolver(state.clone(), c.command_id.clone());
                return e;
            }
            Sent::NotMine => {}
        }
    }
    let c = match joined(&state, &c.command_id).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    match c.command_state() {
        CommandState::Completed => {
            permission_applied(&state, &sid, &rid, last.attempt_no, true).await
        }
        _ => command_problem(&c),
    }
}

async fn permission_applied(
    state: &AppState,
    sid: &str,
    rid: &str,
    attempt_no: i64,
    replayed: bool,
) -> ApiResult {
    // The Executor consumed this request: drop it from the cached list right away so the browser
    // never shows (or re-answers) a card that was already decided.
    let remaining: Vec<Value> = pending_of(sid)
        .into_iter()
        .filter(|p| p.get("id").and_then(|v| v.as_str()) != Some(rid))
        .collect();
    set_pending(sid, remaining);
    let _ = reconcile_attempt(state, sid, attempt_no).await;
    match view_with_pending(state, sid).await {
        Ok(mut v) => {
            if replayed {
                v["replayed"] = json!(true);
            }
            (StatusCode::OK, Json(v))
        }
        Err(e) => e,
    }
}

/// The Executor could not be reached before this request sent anything: the user may simply try
/// again. `None`: another request for the same command did send it.
async fn never_sent(state: &AppState, c: &CommandOut, why: &str) -> Option<ApiResult> {
    let journal = state.journal.as_ref()?;
    match journal.command_withdraw(&c.command_id).await {
        Ok(true) => Some(err(StatusCode::BAD_GATEWAY, "EXECUTOR_UNREACHABLE", why)),
        Ok(false) => None,
        Err(e) => {
            super::commands_api::spawn_resolver(state.clone(), c.command_id.clone());
            Some(registry_failure(&e))
        }
    }
}

pub async fn cancel_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult {
    // The body is optional, also when the client announces JSON.
    let req = if body.is_empty() {
        StopRequest::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(r) => r,
            Err(_) => {
                return err(
                    StatusCode::BAD_REQUEST,
                    "INVALID_REQUEST",
                    "invalid JSON body",
                )
            }
        }
    };
    detached(cancel_session_now(state, headers, sid, req)).await
}

/// There is nothing to stop.
fn not_running() -> ApiResult {
    err(
        StatusCode::CONFLICT,
        "NOT_RUNNING",
        "no running instruction to cancel",
    )
}

/// Stop the running instruction. Stops that arrive while one is under way share its result
/// (E04.06). A stop whose result is unverified can be repeated; that is a new command.
async fn cancel_session_now(
    state: AppState,
    headers: HeaderMap,
    sid: String,
    req: StopRequest,
) -> ApiResult {
    let principal = match authenticate(&state, &headers, true).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let journal = match journal_of(&state) {
        Ok(j) => j.clone(),
        Err(e) => return e,
    };
    let session = match load_owned_session(&state, &principal, &sid).await {
        Ok(s) => s,
        Err(e) => return e,
    };
    let request_id = req.client_request_id.unwrap_or_default();
    if !request_id.is_empty() && !valid_request_id(&request_id) {
        return err(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST_ID",
            "client_request_id must be 8-64 chars [A-Za-z0-9_-]",
        );
    }
    let attempts = match journal.list_attempts(&sid).await {
        Ok(a) => a,
        Err(m) => return journal_failure(m),
    };
    let Some(last) = attempts.last().cloned() else {
        return err(StatusCode::CONFLICT, "NO_ATTEMPT", "session has no attempt");
    };
    // A repeated request is about the attempt it was made for, even if that has ended.
    if !request_id.is_empty() {
        let known = match journal.session_commands(&sid).await {
            Ok(all) => all.into_iter().find(|c| c.request_id == request_id),
            Err(m) => return journal_failure(m),
        };
        if let Some(c) = known {
            let other = req.attempt_id.as_ref().is_some_and(|a| *a != c.attempt_id);
            if c.command_type != CommandKind::SessionStop.as_str() || other {
                return request_id_reused();
            }
            if c.command_state() != CommandState::Accepted {
                return stop_result(&state, &sid, &c.command_id).await;
            }
        }
    }
    match cancelled_in_queue(&journal, &sid, &request_id).await {
        Ok(None) => {}
        Ok(Some(a)) if req.attempt_id.as_ref().is_some_and(|said| *said != a) => {
            return request_id_reused()
        }
        Ok(Some(_)) => return stop_view(&state, &sid, true, true).await,
        Err(m) => return journal_failure(m),
    }
    if req
        .attempt_id
        .as_ref()
        .is_some_and(|a| *a != last.attempt_id)
    {
        return stale_command();
    }
    match take_from_queue(&journal, &last, &principal, &request_id).await {
        Ok(false) => {}
        Ok(true) => return stop_view(&state, &sid, true, false).await,
        Err(e) => return e,
    }
    if !is_terminal(&last) {
        let _ = reconcile_attempt(&state, &sid, last.attempt_no).await;
    }
    let last = match journal.get_attempt(&last.attempt_id).await {
        Ok(Some(a)) => a,
        _ => last,
    };
    if is_terminal(&last) {
        return not_running();
    }
    if last.executor_session_id.is_empty() {
        return err(
            StatusCode::CONFLICT,
            "NOT_DISPATCHED",
            "dispatch outcome unknown; nothing to cancel yet",
        );
    }
    stop_attempt(&state, &journal, &session, &last, &principal, &request_id).await
}

/// Sends the stop of a running attempt through the command ledger and records what came of it.
async fn stop_attempt(
    state: &AppState,
    journal: &agent_hq_backend::journal::Journal,
    session: &AgentSessionOut,
    last: &AttemptOut,
    principal: &str,
    request_id: &str,
) -> ApiResult {
    let sid = session.sid.clone();
    let digest = command_digest(CommandKind::SessionStop, &[&last.attempt_id]);
    let command = NewCommand {
        command_id: &format!("hq-{}-stop", last.attempt_id),
        kind: CommandKind::SessionStop,
        principal,
        request_id,
        hq_session_id: &sid,
        attempt_id: &last.attempt_id,
        workspace_id: &session.workspace_id,
        target: "",
        seq: 1,
        digest: &digest,
    };
    let c = match journal.open_command(&command, true).await {
        Ok(Opened::New(c) | Opened::Existing(c) | Opened::Conflict(c)) => c,
        Ok(Opened::Absent) => return not_running(),
        Ok(Opened::OtherAttempt) => return stale_command(),
        Ok(Opened::RequestIdReused) => return request_id_reused(),
        Err(e) => return registry_failure(&e),
    };
    if c.command_state() != CommandState::Accepted {
        return stop_result(state, &sid, &c.command_id).await;
    }
    let message = json!({
        "type": "CancelRequest",
        "session_id": last.executor_session_id,
        "payload": {"grace_ms": 2000},
    });
    let response = match send_once(state, &c.command_id, message).await {
        Sent::Answered(r) => r,
        Sent::NoAnswer(m) => {
            settle(
                state,
                &c.command_id,
                CommandState::Uncertain,
                "NO_ANSWER",
                &Value::Null,
                &Value::Null,
            )
            .await;
            super::commands_api::spawn_resolver(state.clone(), c.command_id.clone());
            return err(StatusCode::BAD_GATEWAY, "COMMAND_UNCERTAIN", &m);
        }
        Sent::Unreachable(m) => {
            return match never_sent(state, &c, &m).await {
                Some(e) => e,
                None => stop_result(state, &sid, &c.command_id).await,
            }
        }
        Sent::NotRecorded(e) => {
            super::commands_api::spawn_resolver(state.clone(), c.command_id.clone());
            return e;
        }
        Sent::NotMine => return stop_result(state, &sid, &c.command_id).await,
    };
    if response.get("error_code").is_some() {
        settle_by_effect(state, &c.command_id, &Value::Null, &response).await;
        if response["error_code"] == "RUNTIME_NOT_OWNED" {
            return super::ipc_error_status(&response);
        }
        return (StatusCode::BAD_GATEWAY, Json(super::public_view(response)));
    }
    if response["already_ended"] == true {
        // It ended, proven, on its own before the stop reached it: that outcome stands.
        settle(
            state,
            &c.command_id,
            CommandState::Rejected,
            "ALREADY_ENDED",
            &Value::Null,
            &response,
        )
        .await;
        let _ = reconcile_attempt(state, &sid, last.attempt_no).await;
        return ended_before_stop();
    }
    mirror_new_events(state, &last.executor_session_id).await;
    // The Executor claims a clean cancellation only for a verified-clean report; HQ still
    // re-checks the report itself (registry evidence validation) before ending the attempt.
    let claimed_clean = response.get("phase").and_then(|v| v.as_str()) == Some("CANCELLED");
    let native = response
        .get("opencode_session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let (output, truncated) = match assemble_output(state, &last.executor_session_id).await {
        Some(p) => p,
        None => (
            response
                .get("output_tail")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            true,
        ),
    };
    let exit = response
        .get("direct_exit")
        .map(|v| v.to_string())
        .unwrap_or_default();
    let report = response
        .get("report")
        .map(|v| v.to_string())
        .unwrap_or_default();
    let model = response
        .pointer("/driver/model")
        .and_then(|v| v.as_str())
        .filter(|m| !m.is_empty())
        .map(String::from)
        .or_else(|| find_model(&output))
        .unwrap_or_default();
    set_pending(&sid, Vec::new());
    let native_found = if native.is_empty() {
        // The cancel response carries no native id; keep whatever the reconcile already stored
        // or derive it from the assembled output.
        let mut found = String::new();
        for line in output.lines() {
            let t = line.trim();
            if t.starts_with('{') {
                if let Ok(v) = serde_json::from_str::<Value>(t) {
                    if let Some(id) = v.get("sessionID").and_then(|x| x.as_str()) {
                        found = id.to_string();
                        break;
                    }
                }
            }
        }
        found
    } else {
        native.to_string()
    };
    if let Ok(Some(sess)) = journal.get_agent_session(&sid).await {
        record_evidence(state, &sess.workspace_id, last).await;
    }
    let ev = TerminalEvidence {
        source: EvidenceSource::ExecutorCancel,
        command_id: last.command_id.clone(),
        executor_session_id: last.executor_session_id.clone(),
        executor_instance_id: str_of(&response, "executor_instance_id").to_string(),
        reason: "executor_cancel_report".to_string(),
        exit: response
            .get("direct_exit")
            .filter(|v| !v.is_null())
            .cloned(),
        report: response.get("report").filter(|v| !v.is_null()).cloned(),
    };
    // Stop requested, process-tree termination NOT proven: unresolved, claim kept.
    let unverified = AttemptReport {
        attempt_id: &last.attempt_id,
        to: AttemptPhase::CancelUnverified,
        reporter: Some(reporter_of(&response, &last.executor_session_id)),
        basis_rev: None,
        native_session_id: &native_found,
        model: &model,
        last_seq: 0,
        output: &output,
        output_truncated: truncated,
        exit_json: &exit,
        report_json: &report,
        evidence: None,
        obs: Observation::Executor,
    };
    let verified = AttemptReport {
        to: AttemptPhase::Cancelled,
        evidence: Some(&ev),
        ..unverified
    };
    let mut result = Err(RegistryError::EvidenceRejected("not claimed clean".into()));
    if claimed_clean {
        result = journal.apply_report(&verified).await;
        if let Err(RegistryError::EvidenceRejected(why)) = &result {
            eprintln!("[agent-hq-server] cancel evidence for {sid} rejected: {why}");
        }
    }
    let written = match result {
        Ok(()) => AttemptPhase::Cancelled,
        Err(RegistryError::EvidenceRejected(_)) => {
            result = journal.apply_report(&unverified).await;
            AttemptPhase::CancelUnverified
        }
        Err(_) => AttemptPhase::CancelUnverified,
    };
    if let Err(m) = result {
        // The attempt may have ended on its own while the stop was under way: that outcome stands.
        if let Ok(Some(now)) = journal.get_attempt(&last.attempt_id).await {
            if is_terminal(&now) {
                let done = CommandState::Completed;
                settle(
                    state,
                    &c.command_id,
                    done,
                    "ENDED_MEANWHILE",
                    &Value::Null,
                    &response,
                )
                .await;
                return ended_before_stop();
            }
        }
        // The stop itself was carried out; its result is still in the Executor ledger.
        super::commands_api::spawn_resolver(state.clone(), c.command_id.clone());
        return registry_failure(&m);
    }
    let stopped = written == AttemptPhase::Cancelled;
    let (to, why) = if stopped {
        (CommandState::Completed, "")
    } else {
        (CommandState::Uncertain, "STOP_NOT_VERIFIED")
    };
    let result = json!({"stop_verified": stopped});
    settle(state, &c.command_id, to, why, &result, &response).await;
    if stopped {
        queue_api::ring();
    }
    stop_view(state, &sid, stopped, false).await
}

/// Who is named as having cancelled what a former owner left waiting.
const TRANSFER: &str = "system:workspace_transfer";

/// E05.5.2 (S4): a workspace has one owner. When it becomes another's, what its former owner left
/// running or waiting in it is stopped, the way that owner could have stopped it. Not being able
/// to tell whose it is cancels nothing. Nothing is let go before it is proven stopped.
pub(super) fn spawn_transfer_watch(state: AppState) {
    let Some(journal) = state.journal.clone() else {
        return;
    };
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let (Ok(mut open), Ok(waiting)) =
                (journal.list_open_attempts().await, journal.waiting().await)
            else {
                continue;
            };
            for entry in waiting {
                if let Ok(Some(a)) = journal.get_attempt(&entry.attempt_id).await {
                    open.push(a);
                }
            }
            for attempt in open {
                stop_if_transferred(&state, &journal, attempt).await;
            }
        }
    });
}

async fn stop_if_transferred(
    state: &AppState,
    journal: &agent_hq_backend::journal::Journal,
    attempt: AttemptOut,
) {
    let Ok(Some(session)) = journal.get_agent_session(&attempt.sid).await else {
        return;
    };
    let owner = &session.owner_principal;
    if !matches!(
        journal.workspace_taken(owner, &session.workspace_id).await,
        Ok(true)
    ) {
        return;
    }
    let queued = attempt.attempt_phase() == AttemptPhase::Queued;
    if !queued {
        // Asked for once: an unverified stop stays as it is until somebody decides about it.
        let stop = format!("hq-{}-stop", attempt.attempt_id);
        match journal.session_commands(&session.sid).await {
            Ok(all) => {
                // One that never reached the Executor was not asked for yet.
                let sent = |c: &agent_hq_backend::command_ledger::CommandOut| {
                    c.command_id.starts_with(&stop)
                        && c.command_state() != CommandState::Accepted
                        && !(c.command_state() == CommandState::Rejected
                            && ["NOT_SENT", "NOT_RECEIVED"].contains(&c.reason.as_str()))
                };
                if all.iter().any(sent) {
                    return;
                }
            }
            Err(_) => return,
        }
        if attempt.executor_session_id.is_empty() {
            return;
        }
    }
    let audit = |suffix: &str, result: String| agent_hq_backend::checkpoint::Audit {
        audit_id: format!("wt-{}{suffix}", attempt.attempt_id),
        hq_session_id: session.sid.clone(),
        attempt_id: attempt.attempt_id.clone(),
        action: "WORKSPACE_TRANSFER_STOP".into(),
        principal: owner.clone(),
        at_ms: agent_hq_backend::events::now_ms() as i64,
        outcome_json: json!({
            "reason": "WORKSPACE_TRANSFERRED",
            "attempt_id": attempt.attempt_id,
            "executor_session_id": attempt.executor_session_id,
            "executor_instance_id": attempt.executor_instance_id,
            "result": result,
        })
        .to_string(),
    };
    if queued {
        if let Ok(true) = take_from_queue(journal, &attempt, TRANSFER, "").await {
            if let Err(e) = journal.add_audit(&audit("", "CANCELLED".into())).await {
                eprintln!("[agent-hq-server] transfer not recorded in the audit: {e}");
            }
        }
        return;
    }
    // Already on record when an earlier look could not send the stop.
    let _ = journal.add_audit(&audit("", "requested".into())).await;
    // While the Executor cannot be asked, no command is made that cannot be sent.
    if reconcile_attempt(state, &session.sid, attempt.attempt_no)
        .await
        .is_err()
    {
        return;
    }
    let last = match journal.get_attempt(&attempt.attempt_id).await {
        Ok(Some(a)) if !is_terminal(&a) => a,
        _ => return,
    };
    let _ = stop_attempt(state, journal, &session, &last, owner, "").await;
    // The result is on record once: when there is one.
    if let Ok(Some(now)) = journal.get_attempt(&attempt.attempt_id).await {
        if is_terminal(&now) || now.phase == "CANCEL_UNVERIFIED" {
            let _ = journal
                .add_audit(&audit("-result", now.phase.clone()))
                .await;
        }
    }
}

/// Cancel an instruction that still waits. `Ok(false)`: it does not wait any more, so it has to be
/// stopped like any other. While it is on its way to the Executor neither is possible yet, and that
/// is waited for: the two ways of ending it exclude each other in the registry.
async fn take_from_queue(
    journal: &agent_hq_backend::journal::Journal,
    attempt: &AttemptOut,
    principal: &str,
    request_id: &str,
) -> Result<bool, ApiResult> {
    let t0 = std::time::Instant::now();
    loop {
        let now = match journal.get_attempt(&attempt.attempt_id).await {
            Ok(Some(a)) => a,
            Ok(None) => return Err(vanished("attempt")),
            Err(m) => return Err(journal_failure(m)),
        };
        match now.attempt_phase() {
            AttemptPhase::Queued => {
                let done = journal
                    .cancel_queued(&attempt.attempt_id, principal, request_id)
                    .await
                    .map_err(|e| registry_failure(&e))?;
                if done {
                    queue_api::ring();
                    return Ok(true);
                }
            }
            AttemptPhase::Requested
                if now.executor_session_id.is_empty() && t0.elapsed() < ON_ITS_WAY => {}
            _ => return Ok(false),
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// How long a stop waits for an instruction that is being sent right now.
const ON_ITS_WAY: Duration = Duration::from_secs(10);

fn ended_before_stop() -> ApiResult {
    err(
        StatusCode::CONFLICT,
        "NOT_RUNNING",
        "the instruction ended before the stop took effect",
    )
}

/// The result of a stop another request sent (or sends right now): read from the attempt it was for.
async fn stop_result(state: &AppState, sid: &str, command_id: &str) -> ApiResult {
    let c = match joined(state, command_id).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    let journal = match journal_of(state) {
        Ok(j) => j,
        Err(e) => return e,
    };
    let read = || async {
        match journal.get_attempt(&c.attempt_id).await {
            Ok(Some(a)) => Ok(a),
            Ok(None) => Err(vanished("attempt")),
            Err(m) => Err(journal_failure(m)),
        }
    };
    let mut attempt = match read().await {
        Ok(a) => a,
        Err(e) => return e,
    };
    if !is_terminal(&attempt) && attempt.attempt_phase() != AttemptPhase::CancelUnverified {
        let _ = reconcile_attempt(state, sid, attempt.attempt_no).await;
        attempt = match read().await {
            Ok(a) => a,
            Err(e) => return e,
        };
    }
    match attempt.attempt_phase() {
        AttemptPhase::Cancelled => stop_view(state, sid, true, true).await,
        AttemptPhase::CancelUnverified => stop_view(state, sid, false, true).await,
        p if p.is_ended() => ended_before_stop(),
        _ => command_problem(&c),
    }
}

async fn stop_view(state: &AppState, sid: &str, verified: bool, replayed: bool) -> ApiResult {
    continuity_api::observe(state, sid).await;
    match full_view(state, sid).await {
        Ok(mut v) => {
            v["cancellation"] = json!({
                "stop_requested": true,
                "stop_verified": verified,
                "new_execution_blocked": !verified,
            });
            if replayed {
                v["replayed"] = json!(true);
            }
            (StatusCode::OK, Json(v))
        }
        Err(e) => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watcher_never_gives_up_on_an_attempt_that_is_not_settled() {
        for errors in [1, 150, 151, 10_000, u32::MAX] {
            assert!(watcher_pause(None, errors).is_some(), "{errors} errors");
        }
        assert!(watcher_pause(Some(&Recon::Live), 0).is_some());
        assert!(watcher_pause(Some(&Recon::Unresolved), 0).is_some());
        assert!(watcher_pause(Some(&Recon::Terminal), 0).is_none());
        assert!(watcher_pause(Some(&Recon::Gone), 0).is_none());
    }
}
