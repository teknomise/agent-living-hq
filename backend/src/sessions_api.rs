//! E03 session API (browser-mediated native OpenCode sessions).
//!
//! Included from `agent-hq-server.rs` (`#[path]` module) so it shares AppState and the auth /
//! IPC helpers. There is exactly one route to the Executor: `spawn_execution` (the same
//! idempotent intent -> authenticated IPC path used by POST /executions).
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

use super::{
    auth_error, authenticate_request, ipc_call, is_revoked, mirror_new_events, random_hex,
    require_csrf, spawn_execution, AppState, SpawnRequest,
};
use agent_hq_backend::session_store::{AgentSessionOut, AttemptOut};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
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
}

type ApiResult = (StatusCode, Json<Value>);

fn err(status: StatusCode, code: &str, message: &str) -> ApiResult {
    (status, Json(json!({"error": message, "error_code": code})))
}

fn valid_request_id(id: &str) -> bool {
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

async fn authenticate(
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

fn journal_of(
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
fn resolve_workspace_dir(state: &AppState, canonical_path: &str) -> Result<String, ApiResult> {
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

fn status_for_phase(phase: &str) -> &'static str {
    match phase {
        "REQUESTED" | "EXECUTING" => "starting",
        "RUNNING" | "RECONCILED_RUNNING" => "running",
        "COMPLETED" => "completed",
        "FAILED" => "failed",
        "CANCELLED" => "cancelled",
        "CANCEL_UNVERIFIED" => "cancel_unverified",
        _ => "unknown",
    }
}

fn is_terminal(attempt: &AttemptOut) -> bool {
    attempt.ended_ms > 0
}

fn attempt_view(a: &AttemptOut) -> Value {
    let terminal = is_terminal(a);
    let exit: Value = serde_json::from_str(&a.exit_json).unwrap_or(Value::Null);
    let report: Value = serde_json::from_str(&a.report_json).unwrap_or(Value::Null);
    json!({
        "attempt_id": a.attempt_id,
        "attempt_no": a.attempt_no,
        "executor_session_id": if a.executor_session_id.is_empty() { Value::Null } else { json!(a.executor_session_id) },
        "command_id": a.command_id,
        "prompt": a.prompt,
        "phase": a.phase,
        "terminal": terminal,
        "native_session_id": if a.native_session_id.is_empty() { Value::Null } else { json!(a.native_session_id) },
        "started_ms": a.started_ms,
        "ended_ms": if terminal { json!(a.ended_ms) } else { Value::Null },
        "last_seq": a.last_seq,
        // Terminal attempts carry their persisted transcript; a running attempt's live text
        // comes from the WebSocket snapshot + events (authoritative head_seq).
        "output": if terminal { json!(a.output) } else { Value::Null },
        "output_truncated": a.output_truncated,
        // E03.07: what actually changed in the workspace during this attempt (hashes), computed by
        // the Control Plane from the filesystem, never from the model's own claims.
        "evidence": serde_json::from_str::<Value>(&a.evidence_json).unwrap_or(Value::Null),
        "exit": exit,
        "report": report,
        "spawn_count": a.spawn_count,
    })
}

fn session_summary(s: &AgentSessionOut) -> Value {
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
fn workspace_manifest(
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

async fn workspace_dir_of(state: &AppState, workspace_id: &str) -> Option<std::path::PathBuf> {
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
    let _ = journal
        .set_attempt_baseline(attempt_id, &doc.to_string())
        .await;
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
    let _ = journal
        .set_attempt_evidence(&attempt.attempt_id, &doc.to_string())
        .await;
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

fn watchers() -> &'static Mutex<HashSet<String>> {
    static W: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    W.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Persist the outcome of one reconciliation pass. Returns true when the attempt is terminal.
async fn reconcile_attempt(state: &AppState, sid: &str, attempt_no: i64) -> Result<bool, String> {
    let journal = state
        .journal
        .clone()
        .ok_or_else(|| "journal unavailable".to_string())?;
    let attempts = journal.list_attempts(sid).await?;
    let Some(attempt) = attempts.into_iter().find(|a| a.attempt_no == attempt_no) else {
        return Err("attempt not found".to_string());
    };
    if is_terminal(&attempt) {
        return Ok(true);
    }
    // 1) Dispatch outcome not yet known (lost ACK / CP crash): ask the Executor ledger by the
    //    command id. NEVER spawn from here.
    let mut executor_sid = attempt.executor_session_id.clone();
    if executor_sid.is_empty() {
        let q = json!({
            "protocol_version": 1,
            "type": "QueryState",
            "payload": {"idempotency_key": attempt.command_id},
        });
        match ipc_call(state, q).await {
            Ok(resp) if resp.get("ok").and_then(|v| v.as_bool()) == Some(true) => {
                if let Some(found) = resp
                    .get("session_id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    executor_sid = found.to_string();
                    journal
                        .attempt_mark_dispatched(
                            &attempt.attempt_id,
                            &executor_sid,
                            resp.get("spawn_count")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0),
                        )
                        .await?;
                }
            }
            Ok(resp) if resp.get("error_code").and_then(|v| v.as_str()) == Some("NOT_FOUND") => {
                // The Executor ledger has no record of this command: it was never dispatched.
                // Give an in-flight dispatch a short window, then mark FAILED (no redispatch).
                let age = (agent_hq_backend::events::now_ms() as i64) - attempt.started_ms;
                if age > 30_000 {
                    let exit =
                        json!({"error": "dispatch was never recorded by the Executor"}).to_string();
                    journal
                        .attempt_update(
                            &attempt.attempt_id,
                            "FAILED",
                            "",
                            0,
                            true,
                            "",
                            false,
                            &exit,
                            "",
                        )
                        .await?;
                    journal
                        .update_agent_session(sid, "failed", "", "", 0)
                        .await?;
                    return Ok(true);
                }
                return Ok(false);
            }
            _ => return Ok(false),
        }
        if executor_sid.is_empty() {
            return Ok(false);
        }
    }
    // 2) Ask the Executor for the authoritative state of the running/finished process.
    let q = json!({
        "protocol_version": 1,
        "type": "QueryState",
        "session_id": executor_sid,
        "payload": {},
    });
    let resp = ipc_call(state, q).await?;
    if resp.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return Err(format!("executor query failed: {resp}"));
    }
    mirror_new_events(state, &executor_sid).await;
    let phase = resp
        .get("phase")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN")
        .to_string();
    let native = resp
        .get("opencode_session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let head_seq = resp.get("head_seq").and_then(|v| v.as_i64()).unwrap_or(0);
    let tail = resp
        .get("output_tail")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let driver_model = resp
        .pointer("/driver/model")
        .and_then(|v| v.as_str())
        .filter(|m| !m.is_empty())
        .map(String::from);
    let model = driver_model
        .clone()
        .or_else(|| find_model(tail))
        .unwrap_or_default();
    set_pending(
        sid,
        resp.pointer("/driver/pending_permissions")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
    );
    let terminal = matches!(phase.as_str(), "COMPLETED" | "FAILED" | "CANCELLED");
    if terminal {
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
            .unwrap_or(model);
        // Evidence first: the attempt must never be visibly terminal without it.
        if let Ok(Some(sess)) = journal.get_agent_session(sid).await {
            record_evidence(state, &sess.workspace_id, &attempt).await;
        }
        journal
            .attempt_update(
                &attempt.attempt_id,
                &phase,
                &native,
                head_seq,
                true,
                &output,
                truncated,
                &exit,
                &report,
            )
            .await?;
        journal
            .update_agent_session(
                sid,
                status_for_phase(&phase),
                &native,
                &model_full,
                head_seq,
            )
            .await?;
        return Ok(true);
    }
    let stored_phase = match phase.as_str() {
        "RUNNING" | "RECONCILED_RUNNING" | "EXECUTING" => phase.as_str(),
        _ => "UNKNOWN",
    };
    journal
        .attempt_update(
            &attempt.attempt_id,
            stored_phase,
            &native,
            head_seq,
            false,
            "",
            false,
            "",
            "",
        )
        .await?;
    journal
        .update_agent_session(
            sid,
            status_for_phase(stored_phase),
            &native,
            &model,
            head_seq,
        )
        .await?;
    Ok(false)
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
        let mut unknown_streak = 0u32;
        loop {
            match reconcile_attempt(&state, &sid, attempt_no).await {
                Ok(true) => break,
                Ok(false) => {
                    unknown_streak = 0;
                }
                Err(message) => {
                    unknown_streak += 1;
                    if unknown_streak == 1 {
                        eprintln!("[agent-hq-server] reconcile {sid}#{attempt_no}: {message}");
                    }
                    if unknown_streak > 150 {
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        watchers().lock().expect("watchers poisoned").remove(&key);
    });
}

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

/// Dispatch one attempt through the shared spawn path. Replays with the same command id are
/// deduplicated by the intent journal and the Executor ledger.
async fn dispatch_attempt(
    state: &AppState,
    principal: &str,
    session: &AgentSessionOut,
    attempt: &AttemptOut,
    workdir_name: &str,
) -> Result<(), ApiResult> {
    let journal = journal_of(state)?.clone();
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
    };
    let (status, Json(body)) = spawn_execution(state, principal, req).await;
    if status == StatusCode::CREATED || status == StatusCode::OK {
        let executor_sid = body
            .get("session_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let spawn_count = body
            .get("spawn_count")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if executor_sid.is_empty() {
            return Err(err(
                StatusCode::BAD_GATEWAY,
                "NO_EXECUTOR_SESSION",
                "executor returned no session id",
            ));
        }
        let (journal_a, sid, no) = (journal.clone(), session.sid.clone(), attempt.attempt_no);
        journal_a
            .attempt_mark_dispatched(&attempt.attempt_id, &executor_sid, spawn_count)
            .await
            .map_err(|m| err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m))?;
        journal_a
            .update_agent_session(&session.sid, "starting", "", "", 0)
            .await
            .map_err(|m| err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m))?;
        spawn_watcher(state.clone(), sid, no);
        return Ok(());
    }
    let code = body
        .get("error_code")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ambiguous = code.is_empty() || code == "ACK_LOST";
    if ambiguous {
        // Delivery uncertain: keep UNKNOWN, reconcile by command id; never resend.
        journal
            .attempt_update(
                &attempt.attempt_id,
                "UNKNOWN",
                "",
                0,
                false,
                "",
                false,
                "",
                "",
            )
            .await
            .map_err(|m| err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m))?;
        spawn_watcher(state.clone(), session.sid.clone(), attempt.attempt_no);
        return Ok(());
    }
    let exit =
        json!({"error": body.get("error"), "error_code": code, "dispatch": "rejected"}).to_string();
    let _ = journal
        .attempt_update(
            &attempt.attempt_id,
            "FAILED",
            "",
            0,
            true,
            "",
            false,
            &exit,
            "",
        )
        .await;
    let _ = journal
        .update_agent_session(&session.sid, "failed", "", "", 0)
        .await;
    Err((status, Json(body)))
}

async fn load_owned_session(
    state: &AppState,
    principal: &str,
    sid: &str,
) -> Result<AgentSessionOut, ApiResult> {
    let journal = journal_of(state)?;
    match journal.get_agent_session(sid).await {
        Ok(Some(s)) if s.owner_principal == principal => Ok(s),
        Ok(Some(_)) => Err(err(
            StatusCode::FORBIDDEN,
            "FORBIDDEN",
            "session owned by another principal",
        )),
        Ok(None) => Err(err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown session")),
        Err(m) => Err(err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m)),
    }
}

async fn full_view(state: &AppState, sid: &str) -> Result<Value, ApiResult> {
    let journal = journal_of(state)?;
    let s = journal
        .get_agent_session(sid)
        .await
        .map_err(|m| err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown session"))?;
    let attempts = journal
        .list_attempts(sid)
        .await
        .map_err(|m| err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m))?;
    Ok(session_view(&s, &attempts))
}

pub async fn create_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateSessionRequest>,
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
    // Replay of the same request: return the recorded session; re-drive a never-dispatched
    // attempt with the SAME command id (idempotent), never a new one.
    if let Ok(Some(existing)) = journal
        .find_agent_session_by_request(&principal, &req.client_request_id)
        .await
    {
        if let Ok(attempts) = journal.list_attempts(&existing.sid).await {
            if let Some(first) = attempts.first() {
                if first.prompt != prompt {
                    return err(
                        StatusCode::CONFLICT,
                        "REQUEST_ID_REUSED",
                        "client_request_id already used with a different prompt",
                    );
                }
                if first.executor_session_id.is_empty() && !is_terminal(first) {
                    if let Ok(ws) = journal.get_workspace(&existing.workspace_id).await {
                        if let Some(ws) = ws {
                            if let Ok(dir) = resolve_workspace_dir(&state, &ws.canonical_path) {
                                let _ =
                                    dispatch_attempt(&state, &principal, &existing, first, &dir)
                                        .await;
                            }
                        }
                    }
                }
            }
        }
        return match full_view(&state, &existing.sid).await {
            Ok(mut v) => {
                v["replayed"] = json!(true);
                (StatusCode::OK, Json(v))
            }
            Err(e) => e,
        };
    }
    let workspace = match journal.get_workspace(&req.workspace_id).await {
        Ok(Some(w)) => w,
        Ok(None) => return err(StatusCode::NOT_FOUND, "NOT_FOUND", "unknown workspace_id"),
        Err(m) => return err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m),
    };
    if workspace.owner_principal != principal {
        return err(
            StatusCode::FORBIDDEN,
            "FORBIDDEN",
            "workspace owned by another principal",
        );
    }
    let dir = match resolve_workspace_dir(&state, &workspace.canonical_path) {
        Ok(d) => d,
        Err(e) => return e,
    };
    let sid = format!("ses-{}", random_hex(10));
    let title: String = prompt.chars().take(60).collect();
    if let Err(m) = journal
        .create_agent_session(
            &sid,
            &principal,
            &req.client_request_id,
            &req.workspace_id,
            &workspace.name,
            &title,
        )
        .await
    {
        // A concurrent identical request lost the unique-index race: return the winner.
        if let Ok(Some(existing)) = journal
            .find_agent_session_by_request(&principal, &req.client_request_id)
            .await
        {
            if let Ok(mut v) = full_view(&state, &existing.sid).await {
                v["replayed"] = json!(true);
                return (StatusCode::OK, Json(v));
            }
        }
        return err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m);
    }
    let attempt_id = format!("{sid}-a1");
    let command_id = format!("hq-{sid}-a1");
    if let Err(m) = journal
        .create_attempt(
            &attempt_id,
            &sid,
            1,
            &command_id,
            &req.client_request_id,
            &prompt,
            "",
        )
        .await
    {
        return err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m);
    }
    // E03.07: persist the work context next to the identity chain (objective = the prompt).
    {
        let clip = |t: &Option<String>| {
            t.as_deref()
                .map(|v| v.trim().chars().take(2000).collect::<String>())
                .filter(|v| !v.is_empty())
        };
        let (scope, acceptance) = match &req.task {
            Some(t) => (clip(&t.scope), clip(&t.acceptance)),
            None => (None, None),
        };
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
            "scope": scope,
            "acceptance": acceptance,
            "task_revision": 1,
            "agent_profile": {"principal": principal, "revision": profile_revision},
            "created_ms": agent_hq_backend::events::now_ms(),
        });
        if let Err(m) = journal.set_work_context(&sid, &ctx.to_string()).await {
            return err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m);
        }
    }
    let session = match journal.get_agent_session(&sid).await {
        Ok(Some(s)) => s,
        _ => {
            return err(
                StatusCode::BAD_GATEWAY,
                "JOURNAL_ERROR",
                "session vanished after create",
            )
        }
    };
    let attempt = match journal.list_attempts(&sid).await {
        Ok(mut a) if !a.is_empty() => a.remove(0),
        _ => {
            return err(
                StatusCode::BAD_GATEWAY,
                "JOURNAL_ERROR",
                "attempt vanished after create",
            )
        }
    };
    if let Err(e) = dispatch_attempt(&state, &principal, &session, &attempt, &dir).await {
        // The session record (with its FAILED attempt) stays; surface the failure.
        return e;
    }
    match full_view(&state, &sid).await {
        Ok(v) => (StatusCode::CREATED, Json(v)),
        Err(e) => e,
    }
}

pub async fn post_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
    Json(req): Json<MessageRequest>,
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
    let workspace = match journal.get_workspace(&session.workspace_id).await {
        Ok(Some(w)) => w,
        _ => {
            return err(
                StatusCode::CONFLICT,
                "WORKSPACE_GONE",
                "workspace registration no longer exists",
            )
        }
    };
    let dir = match resolve_workspace_dir(&state, &workspace.canonical_path) {
        Ok(d) => d,
        Err(e) => return e,
    };
    // Replay of the same follow-up: re-drive only if never dispatched (same command id).
    if let Ok(Some(existing)) = journal
        .find_attempt_by_request(&sid, &req.client_request_id)
        .await
    {
        if existing.prompt != prompt {
            return err(
                StatusCode::CONFLICT,
                "REQUEST_ID_REUSED",
                "client_request_id already used with a different prompt",
            );
        }
        if existing.executor_session_id.is_empty() && !is_terminal(&existing) {
            let _ = dispatch_attempt(&state, &principal, &session, &existing, &dir).await;
        }
        return match full_view(&state, &sid).await {
            Ok(mut v) => {
                v["replayed"] = json!(true);
                (StatusCode::OK, Json(v))
            }
            Err(e) => e,
        };
    }
    let attempts = match journal.list_attempts(&sid).await {
        Ok(a) => a,
        Err(m) => return err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m),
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
    if !is_terminal(&last) {
        return err(
            StatusCode::CONFLICT,
            "ATTEMPT_RUNNING",
            "the previous instruction is still running",
        );
    }
    let session = journal
        .get_agent_session(&sid)
        .await
        .ok()
        .flatten()
        .unwrap_or(session);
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
    if let Err(m) = journal
        .create_attempt(
            &attempt_id,
            &sid,
            no,
            &command_id,
            &req.client_request_id,
            &prompt,
            &session.native_session_id,
        )
        .await
    {
        // unique(sid, attempt_no): a concurrent follow-up won.
        return err(
            StatusCode::CONFLICT,
            "ATTEMPT_RUNNING",
            &format!("concurrent instruction in progress ({m})"),
        );
    }
    let attempt = match journal.list_attempts(&sid).await {
        Ok(a) => match a.into_iter().find(|x| x.attempt_no == no) {
            Some(x) => x,
            None => {
                return err(
                    StatusCode::BAD_GATEWAY,
                    "JOURNAL_ERROR",
                    "attempt vanished after create",
                )
            }
        },
        Err(m) => return err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m),
    };
    if let Err(e) = dispatch_attempt(&state, &principal, &session, &attempt, &dir).await {
        return e;
    }
    match full_view(&state, &sid).await {
        Ok(v) => (StatusCode::CREATED, Json(v)),
        Err(e) => e,
    }
}

pub async fn list_sessions(State(state): State<AppState>, headers: HeaderMap) -> ApiResult {
    let principal = match authenticate(&state, &headers, false).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let journal = match journal_of(&state) {
        Ok(j) => j.clone(),
        Err(e) => return e,
    };
    let sessions = match journal.list_agent_sessions(&principal).await {
        Ok(s) => s,
        Err(m) => return err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m),
    };
    let mut items = Vec::new();
    for s in &sessions {
        let mut v = session_summary(s);
        let attempts = journal.list_attempts(&s.sid).await.unwrap_or_default();
        v["attempt_count"] = json!(attempts.len());
        v["latest_phase"] = attempts
            .last()
            .map(|a| json!(a.phase))
            .unwrap_or(Value::Null);
        items.push(v);
    }
    (StatusCode::OK, Json(json!({"sessions": items})))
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
    if let Ok(journal) = journal_of(&state) {
        if let Ok(attempts) = journal.list_attempts(&sid).await {
            if let Some(last) = attempts.last() {
                if !is_terminal(last) {
                    let _ = reconcile_attempt(&state, &sid, last.attempt_no).await;
                }
            }
        }
    }
    match full_view(&state, &sid).await {
        Ok(mut v) => {
            v["pending_permissions"] = Value::Array(pending_of(&sid));
            (StatusCode::OK, Json(v))
        }
        Err(e) => e,
    }
}

#[derive(Deserialize)]
pub struct PermissionReply {
    decision: String,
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
    let principal = match authenticate(&state, &headers, true).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    if let Err(e) = load_owned_session(&state, &principal, &sid).await {
        return e;
    }
    if !["once", "reject"].contains(&req.decision.as_str()) {
        return err(
            StatusCode::BAD_REQUEST,
            "INVALID_DECISION",
            "decision must be once or reject",
        );
    }
    let journal = match journal_of(&state) {
        Ok(j) => j.clone(),
        Err(e) => return e,
    };
    let attempts = journal.list_attempts(&sid).await.unwrap_or_default();
    let Some(last) = attempts
        .last()
        .cloned()
        .filter(|a| !is_terminal(a) && !a.executor_session_id.is_empty())
    else {
        return err(
            StatusCode::CONFLICT,
            "NOT_RUNNING",
            "no running instruction is waiting for a decision",
        );
    };
    let data = json!({"kind": "permission_reply", "request_id": rid, "decision": req.decision})
        .to_string();
    let request = json!({
        "protocol_version": 1,
        "type": "InputRequest",
        "session_id": last.executor_session_id,
        "payload": {"data": data},
    });
    let response = match ipc_call(&state, request).await {
        Ok(r) => r,
        Err(m) => return err(StatusCode::BAD_GATEWAY, "EXECUTOR_UNREACHABLE", &m),
    };
    if response.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        let code = response
            .get("error_code")
            .and_then(|v| v.as_str())
            .unwrap_or("INPUT_FAILED");
        let status = if code == "NOT_FOUND" {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::BAD_GATEWAY
        };
        return (status, Json(response));
    }
    // The Executor consumed this request: drop it from the cached list right away so the browser
    // never shows (or re-answers) a card that was already decided.
    let remaining: Vec<Value> = pending_of(&sid)
        .into_iter()
        .filter(|p| p.get("id").and_then(|v| v.as_str()) != Some(rid.as_str()))
        .collect();
    set_pending(&sid, remaining);
    let _ = reconcile_attempt(&state, &sid, last.attempt_no).await;
    match full_view(&state, &sid).await {
        Ok(mut v) => {
            v["pending_permissions"] = Value::Array(pending_of(&sid));
            (StatusCode::OK, Json(v))
        }
        Err(e) => e,
    }
}

pub async fn cancel_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> ApiResult {
    let principal = match authenticate(&state, &headers, true).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let journal = match journal_of(&state) {
        Ok(j) => j.clone(),
        Err(e) => return e,
    };
    if let Err(e) = load_owned_session(&state, &principal, &sid).await {
        return e;
    }
    let attempts = match journal.list_attempts(&sid).await {
        Ok(a) => a,
        Err(m) => return err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m),
    };
    let Some(last) = attempts.last().cloned() else {
        return err(StatusCode::CONFLICT, "NO_ATTEMPT", "session has no attempt");
    };
    if !is_terminal(&last) {
        let _ = reconcile_attempt(&state, &sid, last.attempt_no).await;
    }
    let last = match journal.list_attempts(&sid).await {
        Ok(a) => a.last().cloned().unwrap_or(last),
        Err(_) => last,
    };
    if is_terminal(&last) {
        return err(
            StatusCode::CONFLICT,
            "NOT_RUNNING",
            "no running instruction to cancel",
        );
    }
    if last.executor_session_id.is_empty() {
        return err(
            StatusCode::CONFLICT,
            "NOT_DISPATCHED",
            "dispatch outcome unknown; nothing to cancel yet",
        );
    }
    let request = json!({
        "protocol_version": 1,
        "type": "CancelRequest",
        "session_id": last.executor_session_id,
        "payload": {"grace_ms": 2000},
    });
    let response = match ipc_call(&state, request).await {
        Ok(r) => r,
        Err(m) => return err(StatusCode::BAD_GATEWAY, "EXECUTOR_UNREACHABLE", &m),
    };
    if response.get("error_code").is_some() {
        return (StatusCode::BAD_GATEWAY, Json(response));
    }
    mirror_new_events(&state, &last.executor_session_id).await;
    let clean = response.get("phase").and_then(|v| v.as_str()) == Some("CANCELLED");
    let phase = if clean {
        "CANCELLED"
    } else {
        "CANCEL_UNVERIFIED"
    };
    let native = response
        .get("opencode_session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let (output, truncated) = match assemble_output(&state, &last.executor_session_id).await {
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
        record_evidence(&state, &sess.workspace_id, &last).await;
    }
    if let Err(m) = journal
        .attempt_update(
            &last.attempt_id,
            phase,
            &native_found,
            0,
            true,
            &output,
            truncated,
            &exit,
            &report,
        )
        .await
    {
        return err(StatusCode::BAD_GATEWAY, "JOURNAL_ERROR", &m);
    }
    let _ = journal
        .update_agent_session(&sid, status_for_phase(phase), &native_found, &model, 0)
        .await;
    match full_view(&state, &sid).await {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) => e,
    }
}
