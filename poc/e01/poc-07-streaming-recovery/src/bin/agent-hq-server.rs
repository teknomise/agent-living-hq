//! agent-hq-server (POC07.1): Control Plane with streaming/recovery.
//!
//! HTTP snapshot/command API + WebSocket live distribution over the
//! A09 Option B Executor IPC. Durable command intents and mirrored
//! durable events live in SurrealDB (POC02.2-proven pairing); the
//! Executor ledger remains the dispatch authority and its per-session
//! event spool (written by the Executor even while this CP is down)
//! is the replay source. WebSocket is a distribution path only —
//! never the source of truth for execution state.

use agent_hq_poc07::events::{EventEnvelope, DURABLE};
use agent_hq_poc07::framing::{read_frame, write_frame};
use agent_hq_poc07::journal::Journal;
use agent_hq_poc07::ledger::payload_hash;
use agent_hq_poc07::procfs;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicU64, AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

const PRINCIPAL: &str = "agent-hq-cp";

#[derive(Clone)]
struct AppState {
    socket_path: PathBuf,
    counter: Arc<AtomicU64>,
    registry: Arc<Mutex<HashMap<String, String>>>, // session_id -> idempotency_key
    owners: Arc<Mutex<HashMap<String, String>>>,   // session_id -> principal
    grants: Arc<Mutex<HashMap<String, HashSet<String>>>>, // session_id -> reader principals
    revisions: Arc<Mutex<HashMap<String, i64>>>,   // session_id -> permission_revision
    revoked: Arc<Mutex<HashSet<String>>>,          // principals
    tokens: Arc<HashMap<String, (String, Option<u64>)>>, // principal -> (token, expiry_ms)
    journal: Option<Arc<Journal>>,
    queue_cap: usize,
    drop_spawn_ack: bool,
    subscribers: Arc<AtomicUsize>,
    dropped_total: Arc<AtomicU64>,
    mirror_cursors: Arc<Mutex<HashMap<String, u64>>>,
}

#[derive(Deserialize)]
struct SpawnRequest {
    fixture_mode: String,
    idempotency_key: String,
    prompt: Option<String>,
    model: Option<String>,
    native_session_id: Option<String>,
    workdir: Option<String>,
}

#[derive(Deserialize)]
struct InputRequest {
    data: String,
}

#[derive(Deserialize, Default)]
struct CancelRequest {
    grace_ms: Option<u64>,
}

#[derive(Deserialize)]
struct RevokeRequest {
    principal: String,
}

#[derive(Deserialize)]
struct GrantRequest {
    session_id: String,
    principal: String,
}

fn request_id(counter: &AtomicU64) -> String {
    format!(
        "cp-{}-{}",
        std::process::id(),
        counter.fetch_add(1, Ordering::SeqCst)
    )
}

fn now_ms() -> u64 {
    agent_hq_poc07::events::now_ms()
}

fn parse_tokens(spec: &str) -> HashMap<String, (String, Option<u64>)> {
    let mut map = HashMap::new();
    for entry in spec.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let parts: Vec<&str> = entry.split(':').collect();
        if parts.len() >= 2 {
            let expiry = parts.get(2).and_then(|v| v.parse::<u64>().ok());
            map.insert(
                parts[0].to_string(),
                (parts[1].to_string(), expiry),
            );
        }
    }
    map
}

fn authenticate(
    headers: &HeaderMap,
    tokens: &HashMap<String, (String, Option<u64>)>,
) -> Result<String, (StatusCode, Value)> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .or_else(|| headers.get("x-auth-token").and_then(|v| v.to_str().ok()))
        .unwrap_or("")
        .to_string();
    if token.is_empty() {
        return Err((
            StatusCode::UNAUTHORIZED,
            json!({"error": "missing bearer token", "error_code": "UNAUTHENTICATED"}),
        ));
    }
    for (principal, (expected, expiry)) in tokens.iter() {
        if *expected == token {
            if let Some(exp) = expiry {
                if now_ms() > *exp {
                    return Err((
                        StatusCode::UNAUTHORIZED,
                        json!({"error": "token expired", "error_code": "TOKEN_EXPIRED"}),
                    ));
                }
            }
            return Ok(principal.clone());
        }
    }
    Err((
        StatusCode::UNAUTHORIZED,
        json!({"error": "unknown token", "error_code": "UNAUTHENTICATED"}),
    ))
}

fn is_revoked(state: &AppState, principal: &str) -> bool {
    state
        .revoked
        .lock()
        .expect("revoked mutex poisoned")
        .contains(principal)
}

fn current_revision(state: &AppState, session_id: &str) -> i64 {
    state
        .revisions
        .lock()
        .expect("revisions mutex poisoned")
        .get(session_id)
        .copied()
        .unwrap_or(1)
}

fn can_read(state: &AppState, principal: &str, session_id: &str) -> bool {
    if let Some(set) = state
        .grants
        .lock()
        .expect("grants mutex poisoned")
        .get(session_id)
    {
        if set.contains(principal) {
            return true;
        }
    }
    state
        .owners
        .lock()
        .expect("owners mutex poisoned")
        .get(session_id)
        .map(|owner| owner == principal)
        .unwrap_or(false)
}

async fn resolve_owner(state: &AppState, session_id: &str) -> Option<String> {
    if let Some(owner) = state
        .owners
        .lock()
        .expect("owners mutex poisoned")
        .get(session_id)
        .cloned()
    {
        return Some(owner);
    }
    if let Some(journal) = &state.journal {
        if let Ok(Some(intent)) = journal.get_intent_by_session(session_id).await {
            state
                .owners
                .lock()
                .expect("owners mutex poisoned")
                .insert(session_id.to_string(), intent.principal.clone());
            state
                .revisions
                .lock()
                .expect("revisions mutex poisoned")
                .entry(session_id.to_string())
                .or_insert(intent.permission_revision);
            return Some(intent.principal);
        }
    }
    None
}

fn check_permission_header(
    state: &AppState,
    headers: &HeaderMap,
    session_id: &str,
) -> Result<(), (StatusCode, Value)> {
    if let Some(raw) = headers.get("x-permission-revision").and_then(|v| v.to_str().ok()) {
        if let Ok(rev) = raw.trim().parse::<i64>() {
            if rev != current_revision(state, session_id) {
                return Err((
                    StatusCode::FORBIDDEN,
                    json!({"error": "stale permission revision", "error_code": "STALE_PERMISSION"}),
                ));
            }
        }
    }
    Ok(())
}

async fn ipc_call(state: &AppState, mut value: Value) -> Result<Value, String> {
    if value.get("request_id").is_none() {
        value
            .as_object_mut()
            .expect("ipc request object")
            .insert(
                "request_id".to_string(),
                Value::String(request_id(&state.counter)),
            );
    }
    let mut stream = UnixStream::connect(&state.socket_path)
        .await
        .map_err(|err| format!("executor ipc connect: {err}"))?;
    write_frame(&mut stream, &value)
        .await
        .map_err(|err| format!("executor ipc write: {err}"))?;
    let response = read_frame(&mut stream)
        .await
        .map_err(|err| format!("executor ipc read: {err}"))?
        .ok_or_else(|| "executor ipc closed without a response".to_string())?;
    Ok(response)
}

fn ipc_error_status(response: &Value) -> (StatusCode, Json<Value>) {
    let code = response
        .get("error_code")
        .and_then(|v| v.as_str())
        .unwrap_or("EXECUTOR_ERROR");
    let status = match code {
        "NOT_FOUND" => StatusCode::NOT_FOUND,
        "IDEMPOTENCY_CONFLICT" => StatusCode::CONFLICT,
        "INVALID_REQUEST" => StatusCode::BAD_REQUEST,
        _ => StatusCode::BAD_GATEWAY,
    };
    (status, Json(response.clone()))
}

/// Mirror newly observed durable-class spool events into the SurrealDB
/// journal (best-effort; the spool itself remains authoritative).
async fn mirror_new_events(state: &AppState, session_id: &str) {
    let Some(journal) = state.journal.clone() else {
        return;
    };
    let after = state
        .mirror_cursors
        .lock()
        .expect("mirror cursors poisoned")
        .get(session_id)
        .copied()
        .unwrap_or(0);
    let request = json!({
        "protocol_version": 1,
        "type": "EventFeed",
        "session_id": session_id,
        "payload": {"after_seq": after, "limit": 500},
    });
    let Ok(response) = ipc_call(state, request).await else {
        return;
    };
    let Some(events) = response.get("events").and_then(|v| v.as_array()) else {
        return;
    };
    let mut head = after;
    for event_value in events {
        let Ok(envelope) = serde_json::from_value::<EventEnvelope>(event_value.clone()) else {
            continue;
        };
        if envelope.stream_seq > head {
            head = envelope.stream_seq;
        }
        if envelope.durability == DURABLE {
            if let Err(err) = journal.put_durable_event(&envelope).await {
                if !err.contains("already contains") && !err.contains("unique") {
                    eprintln!("[agent-hq-server] journal mirror failed: {err}");
                }
            }
        }
    }
    state
        .mirror_cursors
        .lock()
        .expect("mirror cursors poisoned")
        .insert(session_id.to_string(), head);
}

async fn healthz(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "agent-hq-server",
        "journal": state.journal.is_some(),
        "active_subscribers": state.subscribers.load(Ordering::SeqCst),
        "dropped_queue_items_total": state.dropped_total.load(Ordering::SeqCst),
    }))
}

fn auth_error(error: (StatusCode, Value)) -> (StatusCode, Json<Value>) {
    (error.0, Json(error.1))
}

async fn create_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SpawnRequest>,
) -> (StatusCode, Json<Value>) {
    let principal = match authenticate(&headers, &state.tokens) {
        Ok(p) => p,
        Err(e) => return auth_error(e),
    };
    if is_revoked(&state, &principal) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "principal revoked", "error_code": "REVOKED"})),
        );
    }
    if req.idempotency_key.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "idempotency_key is required"})),
        );
    }
    if !["echo", "hold", "descendant", "sleep", "ticker", "ticker-fast", "silent", "opencode"].contains(&req.fixture_mode.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "fixture_mode not allowed"})),
        );
    }
    if req.fixture_mode == "opencode" {
        let prompt_ok = req
            .prompt
            .as_deref()
            .map(|p| !p.trim().is_empty())
            .unwrap_or(false);
        if !prompt_ok {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "opencode mode requires a non-empty prompt"})),
            );
        }
    }

    let seq = request_id(&state.counter);
    let session_id = format!("exec-{}-{}", std::process::id(), seq);
    let mut payload = Map::new();
    payload.insert(
        "fixture_mode".to_string(),
        Value::String(req.fixture_mode.clone()),
    );
    if let Some(prompt) = &req.prompt {
        payload.insert("prompt".to_string(), json!(prompt));
    }
    if let Some(model) = &req.model {
        payload.insert("model".to_string(), json!(model));
    }
    if let Some(native_session_id) = &req.native_session_id {
        payload.insert("native_session_id".to_string(), json!(native_session_id));
    }
    if let Some(workdir) = &req.workdir {
        payload.insert("workdir".to_string(), json!(workdir));
    }
    let payload_value = Value::Object(payload.clone());
    let hash = payload_hash(&serde_json::to_string(&payload_value).unwrap_or_default());
    let current_rev = 1i64;

    // Durable intent BEFORE dispatch (mandate §5.1). Replay with the
    // same key+hash returns the recorded session without dispatching;
    // same key with a different hash is a conflict. The Executor
    // ledger independently enforces the same rule at dispatch.
    if let Some(journal) = &state.journal {
        match journal.get_intent(&req.idempotency_key).await {
            Ok(Some(existing)) => {
                if existing.principal != principal {
                    return (
                        StatusCode::FORBIDDEN,
                        Json(json!({"error": "command owned by another principal", "error_code": "FORBIDDEN"})),
                    );
                }
                if existing.payload_hash != hash {
                    return (
                        StatusCode::CONFLICT,
                        Json(json!({"error": "idempotency key already used with a different payload", "error_code": "IDEMPOTENCY_CONFLICT"})),
                    );
                }
                if !existing.session_id.is_empty() {
                    // Reconcile by query; never redispatch.
                    let query = json!({
                        "protocol_version": 1,
                        "type": "QueryState",
                        "session_id": existing.session_id,
                        "payload": {},
                    });
                    return match ipc_call(&state, query).await {
                        Ok(response) => {
                            let mut out = response.clone();
                            if let Some(obj) = out.as_object_mut() {
                                obj.insert("replayed".to_string(), json!(true));
                                obj.insert("command_id".to_string(), json!(req.idempotency_key));
                                obj.insert(
                                    "permission_revision".to_string(),
                                    json!(existing.permission_revision),
                                );
                            }
                            (StatusCode::OK, Json(out))
                        }
                        Err(message) => (
                            StatusCode::BAD_GATEWAY,
                            Json(json!({"error": message})),
                        ),
                    };
                }
                // Intent exists but no session recorded yet (crash window):
                // fall through to dispatch; Executor ledger dedupes.
            }
            Ok(None) => {
                if let Err(message) = journal
                    .put_intent(
                        &req.idempotency_key,
                        &principal,
                        "",
                        &hash,
                        "REQUESTED",
                        current_rev,
                    )
                    .await
                {
                    eprintln!("[agent-hq-server] journal put_intent failed: {message}");
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(json!({"error": format!("journal unavailable: {message}")})),
                    );
                }
            }
            Err(message) => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"error": format!("journal unavailable: {message}")})),
                );
            }
        }
    }

    let request = json!({
        "protocol_version": 1,
        "type": "SpawnRequest",
        "request_id": seq,
        "idempotency_key": req.idempotency_key,
        "session_id": session_id,
        "workspace_id": "poc01-workspace",
        "execution_generation": 1,
        "deadline_ms": 0,
        "payload": payload_value,
    });
    match ipc_call(&state, request).await {
        Ok(response) => {
            if response.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                let recorded_session = response
                    .get("session_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&session_id)
                    .to_string();
                state
                    .registry
                    .lock()
                    .expect("registry mutex poisoned")
                    .insert(recorded_session.clone(), req.idempotency_key.clone());
                state
                    .owners
                    .lock()
                    .expect("owners mutex poisoned")
                    .insert(recorded_session.clone(), principal.clone());
                state
                    .revisions
                    .lock()
                    .expect("revisions mutex poisoned")
                    .entry(recorded_session.clone())
                    .or_insert(current_rev);
                if let Some(journal) = &state.journal {
                    let _ = journal
                        .update_intent(&req.idempotency_key, "EXECUTING", &recorded_session)
                        .await;
                }
                mirror_new_events(&state, &recorded_session).await;
                if state.drop_spawn_ack {
                    // Deterministic lost-ACK injection (T09): the
                    // dispatch already happened durably; the client
                    // must reconcile by command_id, never resend.
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(json!({"error": "simulated lost acknowledgement", "error_code": "ACK_LOST"})),
                    );
                }
                let mut out = response.clone();
                if let Some(obj) = out.as_object_mut() {
                    obj.insert(
                        "permission_revision".to_string(),
                        json!(current_revision(&state, &recorded_session)),
                    );
                    obj.insert("command_id".to_string(), json!(req.idempotency_key));
                }
                (StatusCode::CREATED, Json(out))
            } else {
                ipc_error_status(&response)
            }
        }
        Err(message) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": message})),
        ),
    }
}

async fn authorize_session(
    state: &AppState,
    headers: &HeaderMap,
    session_id: &str,
) -> Result<String, (StatusCode, Value)> {
    let principal = authenticate(headers, &state.tokens)?;
    if is_revoked(state, &principal) {
        return Err((
            StatusCode::FORBIDDEN,
            json!({"error": "principal revoked", "error_code": "REVOKED"}),
        ));
    }
    check_permission_header(state, headers, session_id)?;
    let owner = resolve_owner(state, session_id).await;
    match owner {
        Some(owner) if owner == principal => Ok(principal),
        Some(_) => {
            if can_read(state, &principal, session_id) {
                Ok(principal)
            } else {
                Err((
                    StatusCode::FORBIDDEN,
                    json!({"error": "session owned by another principal", "error_code": "FORBIDDEN"}),
                ))
            }
        }
        None => Err((
            StatusCode::NOT_FOUND,
            json!({"error": "unknown session", "error_code": "NOT_FOUND"}),
        )),
    }
}

async fn query_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
) -> (StatusCode, Json<Value>) {
    if let Err(e) = authorize_session(&state, &headers, &session_id).await {
        return auth_error(e);
    }
    let request = json!({
        "protocol_version": 1,
        "type": "QueryState",
        "session_id": session_id,
        "payload": {},
    });
    match ipc_call(&state, request).await {
        Ok(response) => {
            if response.get("error_code").is_some() {
                ipc_error_status(&response)
            } else {
                mirror_new_events(&state, &session_id).await;
                if let Some(journal) = &state.journal {
                    if let Ok(Some(intent)) = journal.get_intent_by_session(&session_id).await {
                        let phase = response
                            .get("phase")
                            .and_then(|v| v.as_str())
                            .unwrap_or("EXECUTING")
                            .to_string();
                        if ["COMPLETED", "FAILED", "CANCELLED"].contains(&phase.as_str())
                            && intent.state != phase
                        {
                            let _ = journal.update_intent(&intent.command_id, &phase, &session_id).await;
                        }
                    }
                }
                let mut out = response.clone();
                if let Some(obj) = out.as_object_mut() {
                    obj.insert(
                        "permission_revision".to_string(),
                        json!(current_revision(&state, &session_id)),
                    );
                }
                (StatusCode::OK, Json(out))
            }
        }
        Err(message) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": message})),
        ),
    }
}

async fn query_by_command(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(command_id): Path<String>,
) -> (StatusCode, Json<Value>) {
    let principal = match authenticate(&headers, &state.tokens) {
        Ok(p) => p,
        Err(e) => return auth_error(e),
    };
    if is_revoked(&state, &principal) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "principal revoked", "error_code": "REVOKED"})),
        );
    }
    let Some(journal) = &state.journal else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": "journal unavailable", "error_code": "JOURNAL_UNAVAILABLE"})),
        );
    };
    let intent = match journal.get_intent(&command_id).await {
        Ok(Some(intent)) => intent,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "unknown command_id", "error_code": "NOT_FOUND"})),
            )
        }
        Err(message) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({"error": message})),
            )
        }
    };
    if intent.principal != principal {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "command owned by another principal", "error_code": "FORBIDDEN"})),
        );
    }
    if intent.session_id.is_empty() {
        // Intent durable, dispatch outcome not yet evidenced: honest UNKNOWN.
        return (
            StatusCode::OK,
            Json(json!({
                "command_id": command_id,
                "state": "UNKNOWN",
                "journal_state": intent.state,
                "permission_revision": intent.permission_revision,
            })),
        );
    }
    let request = json!({
        "protocol_version": 1,
        "type": "QueryState",
        "session_id": intent.session_id,
        "payload": {"idempotency_key": command_id},
    });
    match ipc_call(&state, request).await {
        Ok(response) => {
            if response.get("error_code").is_some() {
                // Executor has no record either: outcome unprovable -> UNKNOWN.
                (
                    StatusCode::OK,
                    Json(json!({
                        "command_id": command_id,
                        "state": "UNKNOWN",
                        "session_id": intent.session_id,
                        "executor_error": response.get("error_code"),
                    })),
                )
            } else {
                let mut out = response.clone();
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("command_id".to_string(), json!(command_id));
                }
                (StatusCode::OK, Json(out))
            }
        }
        Err(message) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": message})),
        ),
    }
}

async fn cancel_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    body: Option<Json<CancelRequest>>,
) -> (StatusCode, Json<Value>) {
    if let Err(e) = authorize_session(&state, &headers, &session_id).await {
        return auth_error(e);
    }
    let grace_ms = body.and_then(|Json(b)| b.grace_ms).unwrap_or(2000);
    let request = json!({
        "protocol_version": 1,
        "type": "CancelRequest",
        "session_id": session_id,
        "payload": {"grace_ms": grace_ms},
    });
    match ipc_call(&state, request).await {
        Ok(response) => {
            if response.get("error_code").is_some() {
                ipc_error_status(&response)
            } else {
                mirror_new_events(&state, &session_id).await;
                if let Some(journal) = &state.journal {
                    if let Ok(Some(intent)) = journal.get_intent_by_session(&session_id).await {
                        let _ = journal.update_intent(&intent.command_id, "CANCELLED", &session_id).await;
                    }
                }
                (StatusCode::OK, Json(response))
            }
        }
        Err(message) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": message})),
        ),
    }
}

async fn input_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    Json(req): Json<InputRequest>,
) -> (StatusCode, Json<Value>) {
    if let Err(e) = authorize_session(&state, &headers, &session_id).await {
        return auth_error(e);
    }
    if req.data.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "data is required"})),
        );
    }
    let request = json!({
        "protocol_version": 1,
        "type": "InputRequest",
        "session_id": session_id,
        "payload": {"data": req.data},
    });
    match ipc_call(&state, request).await {
        Ok(response) => {
            if response.get("error_code").is_some() {
                ipc_error_status(&response)
            } else {
                (StatusCode::OK, Json(response))
            }
        }
        Err(message) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": message})),
        ),
    }
}

async fn admin_revoke(
    State(state): State<AppState>,
    Json(req): Json<RevokeRequest>,
) -> Json<Value> {
    // POC admin endpoint (loopback disposable boundary only).
    state
        .revoked
        .lock()
        .expect("revoked mutex poisoned")
        .insert(req.principal.clone());
    let mut bumped_sessions = 0usize;
    {
        let mut revisions = state.revisions.lock().expect("revisions mutex poisoned");
        let owners = state.owners.lock().expect("owners mutex poisoned");
        for (session_id, owner) in owners.iter() {
            if *owner == req.principal {
                let entry = revisions.entry(session_id.clone()).or_insert(1);
                *entry += 1;
                bumped_sessions += 1;
            }
        }
    }
    if let Some(journal) = &state.journal {
        let _ = journal.revoke_principal(&req.principal, 2).await;
    }
    Json(json!({"revoked": req.principal, "sessions_bumped": bumped_sessions}))
}

async fn admin_grant(
    State(state): State<AppState>,
    Json(req): Json<GrantRequest>,
) -> Json<Value> {
    state
        .grants
        .lock()
        .expect("grants mutex poisoned")
        .entry(req.session_id.clone())
        .or_default()
        .insert(req.principal.clone());
    Json(json!({"granted": req.principal, "session_id": req.session_id}))
}

async fn executor_query(state: &AppState, session_id: &str) -> Result<Value, String> {
    let request = json!({
        "protocol_version": 1,
        "type": "QueryState",
        "session_id": session_id,
        "payload": {},
    });
    ipc_call(state, request).await
}

async fn executor_feed(
    state: &AppState,
    session_id: &str,
    after_seq: u64,
    limit: u64,
) -> Result<Value, String> {
    let request = json!({
        "protocol_version": 1,
        "type": "EventFeed",
        "session_id": session_id,
        "payload": {"after_seq": after_seq, "limit": limit},
    });
    ipc_call(state, request).await
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> Response {
    // Test-transport fallback: ?token=… when no Authorization header present.
    let mut effective_headers = headers.clone();
    if effective_headers.get("authorization").is_none() {
        if let Some(t) = params.get("token") {
            if let Ok(v) = HeaderValue::from_str(&format!("Bearer {t}")) {
                effective_headers.insert("authorization", v);
            }
        }
    }
    let principal = match authenticate(&effective_headers, &state.tokens) {
        Ok(p) => p,
        Err(e) => return (e.0, Json(e.1)).into_response(),
    };
    if is_revoked(&state, &principal) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "principal revoked", "error_code": "REVOKED"})),
        )
            .into_response();
    }
    let Some(session_id) = params.get("session_id").cloned() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "session_id query parameter is required"})),
        )
            .into_response();
    };
    if let Some(raw_rev) = params.get("permission_revision") {
        if let Ok(rev) = raw_rev.parse::<i64>() {
            if rev != current_revision(&state, &session_id) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({"error": "stale permission revision", "error_code": "STALE_PERMISSION"})),
                )
                    .into_response();
            }
        }
    }
    let owner = resolve_owner(&state, &session_id).await;
    let authorized = match &owner {
        Some(owner) => owner == &principal || can_read(&state, &principal, &session_id),
        None => false,
    };
    if !authorized {
        let status = if owner.is_none() {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::FORBIDDEN
        };
        return (
            status,
            Json(json!({"error": "not authorized for this session", "error_code": "FORBIDDEN"})),
        )
            .into_response();
    }
    let after_seq: u64 = params
        .get("after_seq")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let generation: u64 = params
        .get("generation")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    ws.on_upgrade(move |socket| {
        handle_subscriber(socket, state, principal, session_id, after_seq, generation)
    })
}

async fn handle_subscriber(
    mut socket: WebSocket,
    state: AppState,
    principal: String,
    session_id: String,
    after_seq: u64,
    generation: u64,
) {
    state.subscribers.fetch_add(1, Ordering::SeqCst);
    // --- R1 consistent snapshot: the Executor's QueryState returns
    // (phase, output_tail, head_seq) captured under one entry lock,
    // so the snapshot state is exactly the state as of head_seq H.
    // The client cursor and the feed's oldest available seq only
    // decide snapshot vs resync_required; live delivery starts
    // strictly after H (poller_cursor = H below), so events at or
    // before H can never overwrite this snapshot on the client.
    let snapshot_query = executor_query(&state, &session_id).await;
    let (phase, output_tail, opencode_session_id, head_seq) = match &snapshot_query {
        Ok(v) => (
            v.get("phase").and_then(|p| p.as_str()).unwrap_or("UNKNOWN").to_string(),
            v.get("output_tail").and_then(|t| t.as_str()).unwrap_or("").to_string(),
            v.get("opencode_session_id").cloned().unwrap_or(Value::Null),
            v.get("head_seq").and_then(|s| s.as_u64()).unwrap_or(0),
        ),
        Err(_) => ("UNKNOWN".to_string(), String::new(), Value::Null, 0),
    };
    let feed_probe = executor_feed(&state, &session_id, 0, 1).await;
    let (oldest_seq, feed_head) = match &feed_probe {
        Ok(v) => (
            v.get("oldest_seq").and_then(|s| s.as_u64()).unwrap_or(0),
            v.get("head_seq").and_then(|s| s.as_u64()).unwrap_or(head_seq),
        ),
        Err(_) => (0, head_seq),
    };
    // Fallback only if the query carried no head (older Executor): use
    // the feed head, which is >= the snapshot's true seq; poller still
    // starts at that head, preserving the strictly-after-H rule.
    let snapshot_head = if head_seq > 0 { head_seq } else { feed_head };
    let retention_expired = after_seq > 0 && oldest_seq > after_seq + 1;
    let snapshot_msg = if generation != 1 || retention_expired {
        json!({
            "kind": "resync_required",
            "session_id": session_id,
            "generation": generation,
            "cursor": {"stream_seq": snapshot_head},
            "snapshot": {"phase": phase, "output_tail": output_tail, "opencode_session_id": opencode_session_id},
        })
    } else {
        json!({
            "kind": "snapshot",
            "session_id": session_id,
            "generation": 1,
            "cursor": {"stream_seq": snapshot_head},
            "phase": phase,
            "output_tail": output_tail,
            "opencode_session_id": opencode_session_id,
        })
    };
    if socket
        .send(Message::Text(snapshot_msg.to_string().into()))
        .await
        .is_err()
    {
        state.subscribers.fetch_sub(1, Ordering::SeqCst);
        return;
    }

    let (tx, mut rx) = mpsc::channel::<String>(state.queue_cap.max(1));
    let poller_state = state.clone();
    let poller_principal = principal.clone();
    let poller_session = session_id.clone();
    // R1: live delivery starts strictly after the snapshot head H.
    // Events at or before H are already reflected in the snapshot and
    // are never resent as live events (historical backfill, if a
    // client wants it, is the snapshot's output_tail baseline).
    let mut poller_cursor = snapshot_head;
    let poller = tokio::spawn(async move {
        let mut dropped: u64 = 0;
        let mut last_heartbeat = Instant::now();
        loop {
            if is_revoked(&poller_state, &poller_principal) {
                let _ = tokio::time::timeout(
                    Duration::from_millis(250),
                    tx.send(json!({"kind": "revoked"}).to_string()),
                )
                .await;
                return;
            }
            match executor_feed(&poller_state, &poller_session, poller_cursor, 200).await {
                Ok(feed) => {
                    let head = feed.get("head_seq").and_then(|v| v.as_u64()).unwrap_or(poller_cursor);
                    let oldest = feed.get("oldest_seq").and_then(|v| v.as_u64()).unwrap_or(0);
                    let events = feed
                        .get("events")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    // Retention gap: client's next expected seq is gone.
                    if poller_cursor > 0 && oldest > poller_cursor + 1 {
                        let gap_msg = json!({
                            "kind": "resync_required",
                            "session_id": poller_session,
                            "cursor": {"stream_seq": head},
                            "dropped_events": dropped,
                        })
                        .to_string();
                        match tx.try_send(gap_msg) {
                            Ok(()) => {}
                            Err(_) => {
                                let _ = tokio::time::timeout(
                                    Duration::from_millis(250),
                                    tx.send(json!({"kind": "gap", "dropped_events": dropped}).to_string()),
                                )
                                .await;
                                return;
                            }
                        }
                        poller_cursor = head;
                        mirror_new_events(&poller_state, &poller_session).await;
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                    let mut overflowed = false;
                    for event in &events {
                        let seq = event.get("stream_seq").and_then(|v| v.as_u64()).unwrap_or(0);
                        if seq > poller_cursor {
                            poller_cursor = seq;
                        }
                        let durability = event
                            .get("durability")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let msg = json!({"kind": "event", "event": event}).to_string();
                        match tx.try_send(msg) {
                            Ok(()) => {
                                if dropped > 0 {
                                    // Gap marker is emitted lazily below via flag in next loop;
                                    // here we simply reset after successful delivery boundary.
                                }
                            }
                            Err(mpsc::error::TrySendError::Full(_)) => {
                                if durability == DURABLE || durability == "native" {
                                    // Durable/native must never vanish silently:
                                    // force a gap marker in, then close this subscription.
                                    poller_state.dropped_total.fetch_add(1, Ordering::SeqCst);
                                    let _ = tokio::time::timeout(
                                        Duration::from_millis(250),
                                        tx.send(json!({"kind": "gap", "dropped_events": dropped + 1}).to_string()),
                                    )
                                    .await;
                                    overflowed = true;
                                    break;
                                } else {
                                    dropped += 1;
                                    poller_state.dropped_total.fetch_add(1, Ordering::SeqCst);
                                }
                            }
                            Err(mpsc::error::TrySendError::Closed(_)) => return,
                        }
                    }
                    if overflowed {
                        return;
                    }
                    if dropped > 0 {
                        let gap_msg = json!({"kind": "gap", "dropped_events": dropped}).to_string();
                        if tx.try_send(gap_msg).is_ok() {
                            dropped = 0;
                        }
                    }
                    mirror_new_events(&poller_state, &poller_session).await;
                }
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
            if last_heartbeat.elapsed() >= Duration::from_secs(1) {
                last_heartbeat = Instant::now();
                match tx.try_send(json!({"kind": "heartbeat"}).to_string()) {
                    Ok(()) => {}
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        // Ephemeral: coalesce/drop silently by design (counted in metrics by caller policy).
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => return,
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });

    while let Some(text) = rx.recv().await {
        if socket.send(Message::Text(text.into())).await.is_err() {
            break;
        }
    }
    poller.abort();
    state.subscribers.fetch_sub(1, Ordering::SeqCst);
}

fn write_identity_pin(path: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let pid = std::process::id();
    let uid = unsafe { libc::getuid() };
    let starttime = procfs::read_stat(pid).map(|info| info.starttime).unwrap_or(0);
    let content = format!(
        "principal={PRINCIPAL}\nuid={uid}\npid={pid}\nstarttime={starttime}\ncgroup=\n"
    );
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, &content)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn http_probe(args: &[String]) -> i32 {
    let port: u16 = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(18080);
    let method = args.get(3).cloned().unwrap_or_else(|| "GET".to_string());
    let path = args.get(4).cloned().unwrap_or_else(|| "/healthz".to_string());
    let body = args.get(5).cloned().unwrap_or_default();
    let token = std::env::var("POC07_TOKEN").unwrap_or_default();
    let mut stream = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("http-probe connect: {err}");
            return 1;
        }
    };
    let auth_line = if token.is_empty() {
        String::new()
    } else {
        format!("Authorization: Bearer {token}\r\n")
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n{auth_line}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return 1;
    }
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    print!("{response}");
    0
}

fn env_path(name: &str, fallback: &str) -> PathBuf {
    std::env::var(name).map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(fallback))
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("http-probe") {
        std::process::exit(http_probe(&args));
    }
    let socket_dir = env_path("POC01_SOCKET_DIR", "/tmp/agent-hq-poc01-ipc");
    let socket_path = socket_dir.join("executor.sock");
    let identity_file = env_path(
        "POC01_CP_IDENTITY_FILE",
        "/tmp/agent-hq-poc01-cp.identity",
    );
    let port: u16 = std::env::var("POC01_HTTP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(18080);

    if let Err(err) = write_identity_pin(&identity_file) {
        eprintln!("[agent-hq-server] failed to write identity pin: {err}");
        std::process::exit(1);
    }

    let tokens_spec = std::env::var("POC07_TOKENS").unwrap_or_default();
    let tokens = Arc::new(parse_tokens(&tokens_spec));
    if tokens.is_empty() {
        eprintln!("[agent-hq-server] WARNING: POC07_TOKENS empty; all authenticated routes will 401");
    }

    let journal: Option<Arc<Journal>> = match std::env::var("POC07_SURREAL_URL") {
        Ok(url) if !url.is_empty() => {
            let ns = std::env::var("POC07_SURREAL_NS").unwrap_or_else(|_| "poc07ns".to_string());
            let db = std::env::var("POC07_SURREAL_DB").unwrap_or_else(|_| "poc07".to_string());
            let user = std::env::var("POC07_SURREAL_USER").unwrap_or_else(|_| "root".to_string());
            let pass = std::env::var("POC07_SURREAL_PASS").unwrap_or_default();
            match Journal::connect(&url, &ns, &db, &user, &pass).await {
                Ok(journal) => {
                    if let Err(err) = journal.ensure_schema().await {
                        eprintln!("[agent-hq-server] journal schema failed: {err}");
                        std::process::exit(1);
                    }
                    eprintln!("[agent-hq-server] journal connected url={url} ns={ns} db={db}");
                    Some(Arc::new(journal))
                }
                Err(err) => {
                    eprintln!("[agent-hq-server] journal connect failed: {err}");
                    std::process::exit(1);
                }
            }
        }
        _ => None,
    };

    let queue_cap: usize = std::env::var("POC07_QUEUE_CAP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(64);
    let state = AppState {
        socket_path,
        counter: Arc::new(AtomicU64::new(1)),
        registry: Arc::new(Mutex::new(HashMap::new())),
        owners: Arc::new(Mutex::new(HashMap::new())),
        grants: Arc::new(Mutex::new(HashMap::new())),
        revisions: Arc::new(Mutex::new(HashMap::new())),
        revoked: Arc::new(Mutex::new(HashSet::new())),
        tokens,
        journal,
        queue_cap,
        drop_spawn_ack: std::env::var("POC07_DROP_SPAWN_ACK").map(|v| v == "1").unwrap_or(false),
        subscribers: Arc::new(AtomicUsize::new(0)),
        dropped_total: Arc::new(AtomicU64::new(0)),
        mirror_cursors: Arc::new(Mutex::new(HashMap::new())),
    };
    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/executions", post(create_execution))
        .route("/executions/by-command/{command_id}", get(query_by_command))
        .route("/executions/{id}", get(query_execution))
        .route("/executions/{id}/cancel", post(cancel_execution))
        .route("/executions/{id}/input", post(input_execution))
        .route("/admin/revoke", post(admin_revoke))
        .route("/admin/grant", post(admin_grant))
        .route("/ws", get(ws_handler))
        .with_state(state);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind CP HTTP listener");
    eprintln!("[agent-hq-server] listening http://{addr} pid={}", std::process::id());
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("serve");
}
