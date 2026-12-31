//! agent-hq-server (POC07.1): Control Plane with streaming/recovery.
//!
//! HTTP snapshot/command API + WebSocket live distribution over the
//! A09 Option B Executor IPC. Durable command intents and mirrored
//! durable events live in SurrealDB (POC02.2-proven pairing); the
//! Executor ledger remains the dispatch authority and its per-session
//! event spool (written by the Executor even while this CP is down)
//! is the replay source. WebSocket is a distribution path only —
//! never the source of truth for execution state.

use agent_hq_backend::events::{EventEnvelope, DURABLE};
use agent_hq_backend::framing::{read_frame, write_frame};
use agent_hq_backend::journal::Journal;
use agent_hq_backend::ledger::payload_hash;
use agent_hq_backend::liveness::{retry_pause_ms, ExecutorSeen, Link};
use agent_hq_backend::procfs;
use agent_hq_backend::revocation::Decision;
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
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

#[path = "../app_stream.rs"]
mod app_stream;
#[path = "../attention_api.rs"]
mod attention_api;
#[path = "../commands_api.rs"]
mod commands_api;
#[path = "../continuity_api.rs"]
mod continuity_api;
#[path = "../queue_api.rs"]
mod queue_api;
#[path = "../sessions_api.rs"]
mod sessions_api;

use agent_hq_backend::command_ledger::{
    command_digest, input_comparable, input_digest, CommandKind, CommandOut, CommandState,
    NewCommand,
};
use agent_hq_backend::session_state::{NEVER_SPAWNED_CODES, TRANSIENT_REFUSALS};
use commands_api::{
    command_problem, command_view, detached, find_execution, joined, send_once, settle,
    settle_by_effect, spawn_resolver, Sent,
};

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
    query_timeout: Duration,
    command_timeout: Duration,
    heartbeat_every: Duration,
    heartbeat_timeout: Duration,
    /// The one place that knows whether the Executor answers. Every exchange with it reports here.
    executor: Arc<Mutex<ExecutorSeen>>,
    /// Rung when the Executor answers again, or another one answers: whoever waits looks at once.
    executor_back: Arc<tokio::sync::Notify>,
    /// Set by the operator: the queue takes everything in and lets nothing go.
    /// How long something stays unclear before a human is asked (E04.07).
    attention_grace: Duration,
    /// First pause before a refused instruction is tried again (E0403-R1).
    queue_backoff_ms: i64,
    /// The first pause after a provider failure that names no time (E04.10).
    quota_backoff_ms: i64,
    queue_paused: bool,
    /// The owners: they may revoke accounts. (There are no roles yet.) The initial owner and
    /// whoever `AHQ_OWNER_PRINCIPALS` names.
    admins: Arc<Vec<String>>,
    /// One decision about an account at a time: what is stored and what is refused stay one.
    revoking: Arc<tokio::sync::Mutex<()>>,
    drop_spawn_ack: bool,
    subscribers: Arc<AtomicUsize>,
    dropped_total: Arc<AtomicU64>,
    mirror_cursors: Arc<Mutex<HashMap<String, u64>>>,
    // E02 additions.
    workspace_root: Option<PathBuf>,
    login_attempts: Arc<Mutex<HashMap<String, Vec<u64>>>>,
}

#[derive(Deserialize)]
struct SpawnRequest {
    fixture_mode: String,
    idempotency_key: String,
    prompt: Option<String>,
    model: Option<String>,
    native_session_id: Option<String>,
    workdir: Option<String>,
    /// The reservation. Set by the Control Plane only, never taken from a request.
    #[serde(skip)]
    resources: Option<Value>,
}

#[derive(Deserialize)]
struct InputRequest {
    data: String,
    /// Identifies this input: the same id is never written twice (E04.06).
    #[serde(default)]
    idempotency_key: Option<String>,
}

#[derive(Deserialize)]
struct LoginRequest {
    principal: String,
    password: String,
}

#[derive(Deserialize)]
struct RegisterWorkspaceRequest {
    name: String,
}

#[derive(Deserialize)]
struct SelectWorkspaceRequest {
    workspace_id: String,
}

#[derive(Deserialize, Default)]
struct CancelRequest {
    grace_ms: Option<u64>,
    #[serde(default)]
    idempotency_key: Option<String>,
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
    agent_hq_backend::events::now_ms()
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
            map.insert(parts[0].to_string(), (parts[1].to_string(), expiry));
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

fn sha256_hex(input: &str) -> String {
    format!("{:x}", Sha256::digest(input.as_bytes()))
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        use std::io::Read as _;
        let _ = file.read_exact(&mut buf);
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut argon2::password_hash::rand_core::OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

fn verify_password(password: &str, stored_hash: &str) -> bool {
    match PasswordHash::new(stored_hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    let cookie = headers.get("cookie").and_then(|v| v.to_str().ok())?;
    for part in cookie.split(';') {
        let part = part.trim();
        if let Some(value) = part.strip_prefix("ahq_session=") {
            return Some(value.to_string());
        }
    }
    None
}

/// Unified authentication: DB-backed opaque session cookie first
/// (E02), then static bearer tokens (POC07 regression compatibility).
/// Returns (principal, via_cookie).
async fn authenticate_request(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(String, bool), (StatusCode, Value)> {
    if let Some(token) = cookie_token(headers) {
        let Some(journal) = &state.journal else {
            return Err((
                StatusCode::UNAUTHORIZED,
                json!({"error": "session store unavailable", "error_code": "UNAUTHENTICATED"}),
            ));
        };
        let token_hash = sha256_hex(&token);
        match journal.get_session(&token_hash).await {
            Ok(Some(session)) if is_revoked(state, &session.principal) => {
                return Err(revoked_answer())
            }
            Ok(Some(session)) if !session.revoked && (session.expires_ms as u64) > now_ms() => {
                return Ok((session.principal, true));
            }
            Ok(_) => {
                return Err((
                    StatusCode::UNAUTHORIZED,
                    json!({"error": "session expired or revoked", "error_code": "SESSION_INVALID"}),
                ))
            }
            // Refused, but not because of the login: the store cannot be asked (R2C F5).
            Err(_) => {
                return Err((
                    StatusCode::SERVICE_UNAVAILABLE,
                    json!({"error": "session store unavailable", "error_code": "JOURNAL_UNAVAILABLE"}),
                ))
            }
        }
    }
    let by_token = authenticate(headers, &state.tokens);
    // A token is in no session table that a revocation ends: the stored decisions are asked.
    if by_token.is_ok() {
        enforce_stored_revocations(state).await;
    }
    match by_token {
        Ok(principal) if is_revoked(state, &principal) => Err(revoked_answer()),
        Ok(principal) => Ok((principal, false)),
        Err(err) => Err(err),
    }
}

fn revoked_answer() -> (StatusCode, Value) {
    (
        StatusCode::FORBIDDEN,
        json!({"error": "principal revoked", "error_code": "REVOKED"}),
    )
}

fn origin_ok(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let Some(host) = headers.get("host").and_then(|v| v.to_str().ok()) else {
        return false;
    };
    // Origin is scheme://host[:port]; compare the authority part.
    let authority = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or(origin);
    authority == host
}

fn require_csrf(headers: &HeaderMap, via_cookie: bool) -> Result<(), (StatusCode, Value)> {
    if !via_cookie {
        return Ok(());
    }
    let header_ok = headers
        .get("x-ahq-csrf")
        .and_then(|v| v.to_str().ok())
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    if !header_ok || !origin_ok(headers) {
        return Err((
            StatusCode::FORBIDDEN,
            json!({"error": "CSRF validation failed", "error_code": "CSRF_FAILED"}),
        ));
    }
    Ok(())
}

fn login_rate_exceeded(state: &AppState, key: &str) -> bool {
    let now = now_ms();
    let mut map = state.login_attempts.lock().expect("rate mutex poisoned");
    let entry = map.entry(key.to_string()).or_default();
    entry.retain(|t| now.saturating_sub(*t) < 60_000);
    entry.len() >= 5
}

fn record_login_failure(state: &AppState, key: &str) {
    let mut map = state.login_attempts.lock().expect("rate mutex poisoned");
    map.entry(key.to_string()).or_default().push(now_ms());
}

fn clear_login_failures(state: &AppState, key: &str) {
    let mut map = state.login_attempts.lock().expect("rate mutex poisoned");
    map.remove(key);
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
        if let Ok(Some(intent)) = journal.command_of_execution(session_id).await {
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
    if let Some(raw) = headers
        .get("x-permission-revision")
        .and_then(|v| v.to_str().ok())
    {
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

/// One request to the Executor, with a deadline: an Executor that is there and does not answer must
/// not hold anybody up. For a command, running out of time says nothing about its effect; the caller
/// records it as uncertain and looks it up, and never sends it again.
async fn ipc_call(state: &AppState, value: Value) -> Result<Value, String> {
    let effectful = matches!(
        value["type"].as_str(),
        Some("SpawnRequest" | "CancelRequest" | "InputRequest")
    );
    let limit = if effectful {
        state.command_timeout
    } else {
        state.query_timeout
    };
    let started = Instant::now();
    match tokio::time::timeout(limit, ipc_exchange(state, value)).await {
        Ok(Ok(answer)) => {
            note_answer(state, &answer);
            Ok(answer)
        }
        Ok(Err(m)) => {
            // A full queue of waiting connections: somebody holds the socket and does not serve it.
            let full = m.starts_with(IPC_CONNECT) && m.contains("(os error 11)");
            let link = if full {
                Link::Unresponsive
            } else {
                Link::Disconnected
            };
            note_failure(state, link, &m, started);
            Err(m)
        }
        Err(_) => {
            let m = format!("executor did not answer within {limit:?}");
            // A command may simply take long; only an unanswered question says something.
            if !effectful {
                note_failure(state, Link::Unresponsive, &m, started);
            }
            Err(m)
        }
    }
}

const IPC_CONNECT: &str = "executor ipc connect";

fn executor_seen(state: &AppState) -> ExecutorSeen {
    state.executor.lock().expect("executor mutex").clone()
}

fn note_answer(state: &AppState, answer: &Value) {
    let mut seen = state.executor.lock().expect("executor mutex");
    if seen.answered(answer, now_ms()) {
        eprintln!(
            "[agent-hq-server] executor {} is responsive (before: {})",
            seen.instance_id, seen.previous_instance_id
        );
        drop(seen);
        state.executor_back.notify_waiters();
    }
}

fn note_failure(state: &AppState, link: Link, why: &str, asked: Instant) {
    let mut seen = state.executor.lock().expect("executor mutex");
    if seen.failed(link, why, asked, now_ms()) {
        eprintln!("[agent-hq-server] executor is {}: {why}", link.as_str());
    }
}

/// One question at a time, at a fixed distance, and only when nothing else was answered meanwhile.
/// It never does anything about what it finds.
fn spawn_heartbeat(state: AppState) {
    tokio::spawn(async move {
        loop {
            let seen = executor_seen(&state);
            let quiet = seen
                .answered_at
                .is_none_or(|t| t.elapsed() >= state.heartbeat_every);
            // Only this question is answered with the means of the Executor.
            if quiet || !seen.containment.is_object() {
                ping_executor(&state, false).await.ok();
            }
            tokio::time::sleep(state.heartbeat_every).await;
        }
    });
}

async fn ping_executor(state: &AppState, admission: bool) -> Result<Value, String> {
    let started = Instant::now();
    let mut ping = json!({"protocol_version": 1, "type": "Ping"});
    if admission {
        ping["payload"] = json!({"admission": true});
    }
    let limit = state.heartbeat_timeout;
    match tokio::time::timeout(limit, ipc_call(state, ping)).await {
        Ok(answer) => answer,
        Err(_) => {
            let m = format!("no heartbeat within {limit:?}");
            note_failure(state, Link::Unresponsive, &m, started);
            Err(m)
        }
    }
}

/// State of the one Executor behind this Control Plane, for everybody who is logged in.
async fn executor_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    match authenticate_request(&state, &headers).await {
        Ok((principal, _)) if !is_revoked(&state, &principal) => {}
        Ok(_) => return sessions_api::err(StatusCode::FORBIDDEN, "REVOKED", "principal revoked"),
        Err(e) => return auth_error(e),
    }
    let seen = executor_seen(&state);
    let mut v = seen.view();
    v["containment"] = seen.containment_view();
    v["runtime"] = seen.runtime.clone();
    v["heartbeat_ms"] = json!(state.heartbeat_every.as_millis() as u64);
    v["heartbeat_timeout_ms"] = json!(state.heartbeat_timeout.as_millis() as u64);
    (StatusCode::OK, Json(v))
}

async fn ipc_exchange(state: &AppState, mut value: Value) -> Result<Value, String> {
    if value.get("request_id").is_none() {
        value.as_object_mut().expect("ipc request object").insert(
            "request_id".to_string(),
            Value::String(request_id(&state.counter)),
        );
    }
    let mut stream = UnixStream::connect(&state.socket_path)
        .await
        .map_err(|err| format!("{IPC_CONNECT}: {err}"))?;
    write_frame(&mut stream, &value)
        .await
        .map_err(|err| format!("executor ipc write: {err}"))?;
    let response = read_frame(&mut stream)
        .await
        .map_err(|err| format!("executor ipc read: {err}"))?
        .ok_or_else(|| "executor ipc closed without a response".to_string())?;
    Ok(response)
}

/// Which provider key and service a folder uses is between the Executor and the Control Plane:
/// no client is told, not even the owner of the execution.
fn public_view(mut answer: Value) -> Value {
    if let Some(driver) = answer.get_mut("driver").and_then(Value::as_object_mut) {
        driver.remove("sources");
        driver.remove("route");
    }
    answer
}

fn ipc_error_status(response: &Value) -> (StatusCode, Json<Value>) {
    let code = response
        .get("error_code")
        .and_then(|v| v.as_str())
        .unwrap_or("EXECUTOR_ERROR");
    let status = match code {
        "NOT_FOUND" => StatusCode::NOT_FOUND,
        "IDEMPOTENCY_CONFLICT"
        | "COMMAND_VOID"
        | "LEDGER_CHANGED"
        | "RUNTIME_BUSY"
        | "CAPACITY_INSUFFICIENT"
        | "POLICY_CHANGED"
        | "LIMIT_NOT_APPLIED"
        | "RUNTIME_NOT_OWNED" => StatusCode::CONFLICT,
        "EXECUTOR_CLOSING" => StatusCode::SERVICE_UNAVAILABLE,
        "INVALID_REQUEST" => StatusCode::BAD_REQUEST,
        _ => StatusCode::BAD_GATEWAY,
    };
    (status, Json(public_view(response.clone())))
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

/// Open to anybody: whether the service answers. Nothing about who uses it.
async fn healthz(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "agent-hq-server",
        "journal": state.journal.is_some(),
    }))
}

/// Counts over all accounts, for the owners only.
async fn diagnostics(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    let caller = match authenticate_request(&state, &headers).await {
        Ok((principal, _)) => principal,
        Err(e) => return auth_error(e),
    };
    if is_revoked(&state, &caller) {
        return auth_error(revoked_answer());
    }
    if !state.admins.contains(&caller) {
        return forbidden("only an owner reads the diagnostics");
    }
    (
        StatusCode::OK,
        Json(json!({
            "active_subscribers": state.subscribers.load(Ordering::SeqCst),
            "dropped_queue_items_total": state.dropped_total.load(Ordering::SeqCst),
        })),
    )
}

fn auth_error(error: (StatusCode, Value)) -> (StatusCode, Json<Value>) {
    (error.0, Json(error.1))
}

async fn create_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SpawnRequest>,
) -> (StatusCode, Json<Value>) {
    let (principal, via_cookie) = match authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
        Err(e) => return auth_error(e),
    };
    if let Err(e) = require_csrf(&headers, via_cookie) {
        return auth_error(e);
    }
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
    // Ids of this shape are given out by the Control Plane itself.
    if req.idempotency_key.starts_with("hq-") || req.idempotency_key.contains(':') {
        return sessions_api::err(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST_ID",
            "idempotency_key may not start with hq- or contain a colon",
        );
    }
    // Native work belongs to a session: only there are the owner of the workspace, the single
    // active instruction and the native session checked. No caller gets around that (E04.06 N7).
    if req.fixture_mode == "opencode"
        || req.model.is_some()
        || req.native_session_id.is_some()
        || req.workdir.is_some()
    {
        return sessions_api::err(
            StatusCode::FORBIDDEN,
            "USE_SESSIONS_API",
            "native sessions are started through POST /sessions only",
        );
    }
    if ![
        "echo",
        "hold",
        "descendant",
        "sleep",
        "ticker",
        "ticker-fast",
        "silent",
    ]
    .contains(&req.fixture_mode.as_str())
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "fixture_mode not allowed"})),
        );
    }

    detached(start_execution(state, principal, req)).await
}

fn no_journal() -> (StatusCode, Json<Value>) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": "journal unavailable", "error_code": "JOURNAL_UNAVAILABLE"})),
    )
}

/// POST /executions: store the command, send it once, answer. A repeated request gets the recorded
/// execution; it is never dispatched again.
async fn start_execution(
    state: AppState,
    principal: String,
    req: SpawnRequest,
) -> (StatusCode, Json<Value>) {
    let Some(journal) = state.journal.clone() else {
        return no_journal();
    };
    let payload = spawn_payload(&req);
    let hash = payload_hash(&payload.to_string());
    let command = NewCommand {
        command_id: &req.idempotency_key,
        kind: CommandKind::ExecutionStart,
        principal: &principal,
        request_id: "",
        hq_session_id: "",
        attempt_id: "",
        workspace_id: "",
        target: "",
        seq: 1,
        digest: &hash,
    };
    let c = match journal.put_command(&command).await {
        Ok(Ok(new)) => new,
        Ok(Err(earlier)) => {
            if let Err(e) = same_command(&earlier, &command) {
                return e;
            }
            earlier
        }
        Err(e) => return sessions_api::registry_failure(&e),
    };
    if c.command_state() == CommandState::Accepted {
        let (status, Json(body)) = send_spawn(&state, &principal, &c.command_id, payload).await;
        match body["error_code"].as_str() {
            Some("COMMAND_ALREADY_SENT") => {}
            Some("NOT_SENT") => return (status, Json(body["cause"].clone())),
            _ => return (status, Json(body)),
        }
    }
    let c = match find_execution(&state, &c.command_id).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    if c.session_id.is_empty() {
        return command_problem(&c);
    }
    remember_execution(&state, &c.session_id, &c.command_id, &principal);
    let query = json!({
        "protocol_version": 1,
        "type": "QueryState",
        "session_id": c.session_id,
        "payload": {"idempotency_key": c.command_id},
    });
    match ipc_call(&state, query).await {
        Ok(mut out) => {
            out["replayed"] = json!(true);
            out["command_id"] = json!(c.command_id);
            out["permission_revision"] = json!(c.permission_revision);
            (StatusCode::OK, Json(public_view(out)))
        }
        Err(message) => (StatusCode::BAD_GATEWAY, Json(json!({"error": message}))),
    }
}

/// An id stands for one command of one owner with one content.
fn same_command(
    earlier: &CommandOut,
    now: &NewCommand<'_>,
) -> Result<(), (StatusCode, Json<Value>)> {
    if earlier.principal != now.principal {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error": "command owned by another principal", "error_code": "FORBIDDEN"})),
        ));
    }
    let input = now.kind == CommandKind::ExecutionInput;
    if input
        && earlier.command_type == now.kind.as_str()
        && !input_comparable(&earlier.payload_hash)
    {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({
                "error": "this input was given before the server restarted; it is not repeated, and whether it is the same cannot be checked any more",
                "error_code": "INPUT_NOT_COMPARABLE",
                "command": command_view(earlier),
            })),
        ));
    }
    if earlier.payload_hash != now.digest || earlier.command_type != now.kind.as_str() {
        return Err((
            StatusCode::CONFLICT,
            Json(
                json!({"error": "idempotency key already used with a different payload", "error_code": "IDEMPOTENCY_CONFLICT"}),
            ),
        ));
    }
    Ok(())
}

fn spawn_payload(req: &SpawnRequest) -> Value {
    let mut payload = Map::new();
    payload.insert("fixture_mode".to_string(), json!(req.fixture_mode));
    for (name, value) in [
        ("prompt", &req.prompt),
        ("model", &req.model),
        ("native_session_id", &req.native_session_id),
        ("workdir", &req.workdir),
    ] {
        if let Some(value) = value {
            payload.insert(name.to_string(), json!(value));
        }
    }
    if let Some(r) = &req.resources {
        payload.insert("resources".to_string(), r.clone());
    }
    Value::Object(payload)
}

fn remember_execution(state: &AppState, execution: &str, command_id: &str, principal: &str) {
    let put = |map: &Mutex<HashMap<String, String>>, value: &str| {
        map.lock()
            .expect("execution map mutex poisoned")
            .insert(execution.to_string(), value.to_string());
    };
    put(&state.registry, command_id);
    put(&state.owners, principal);
    state
        .revisions
        .lock()
        .expect("revisions mutex poisoned")
        .entry(execution.to_string())
        .or_insert(1);
}

/// Send the stored command that starts an execution. Used by POST /executions and by the session
/// API; there is no second route to the Executor.
///
/// `EXECUTOR_UNREACHABLE` / `NOT_SENT`: certainly not sent by this call. `COMMAND_ALREADY_SENT`:
/// another call has it. `COMMAND_UNCERTAIN`: sent, no usable answer.
async fn send_spawn(
    state: &AppState,
    principal: &str,
    command_id: &str,
    payload: Value,
) -> (StatusCode, Json<Value>) {
    let refuse = |status: StatusCode, code: &str, message: &str| {
        (
            status,
            Json(json!({"error": message, "error_code": code, "command_id": command_id})),
        )
    };
    let Some(journal) = state.journal.clone() else {
        return no_journal();
    };
    let message = json!({
        "type": "SpawnRequest",
        // Random, not pid + counter: both repeat when the Control Plane restarts in a container,
        // and a repeated id would let one attempt's process answer for another attempt (R2B F3).
        "session_id": format!("exec-{}", random_hex(12)),
        "workspace_id": "poc01-workspace",
        "execution_generation": 1,
        "deadline_ms": 0,
        "payload": payload,
    });
    let response = match send_once(state, command_id, message).await {
        Sent::Answered(r) => r,
        Sent::NoAnswer(m) => {
            let (to, why) = (CommandState::Uncertain, "NO_ANSWER");
            settle(state, command_id, to, why, &Value::Null, &Value::Null).await;
            return refuse(StatusCode::BAD_GATEWAY, "COMMAND_UNCERTAIN", &m);
        }
        Sent::NotMine => {
            return refuse(
                StatusCode::CONFLICT,
                "COMMAND_ALREADY_SENT",
                "this command was already sent",
            )
        }
        Sent::Unreachable(m) => return refuse(StatusCode::BAD_GATEWAY, "EXECUTOR_UNREACHABLE", &m),
        Sent::NotRecorded((status, Json(cause))) => {
            return (
                status,
                Json(json!({"error_code": "NOT_SENT", "cause": cause})),
            )
        }
    };
    let code = response["error_code"].as_str().unwrap_or("");
    if response["ok"] != true {
        let to = if NEVER_SPAWNED_CODES.contains(&code) {
            CommandState::Rejected
        } else {
            CommandState::Uncertain
        };
        // A refusal that will pass leaves a queued instruction's command open: it goes back to the
        // queue (`dispatch_attempt`).
        let queued = TRANSIENT_REFUSALS.contains(&code)
            && matches!(journal.command(command_id).await, Ok(Some(c)) if !c.attempt_id.is_empty());
        if !queued {
            settle(state, command_id, to, code, &Value::Null, &response).await;
        }
        return ipc_error_status(&response);
    }
    let execution = response["session_id"].as_str().unwrap_or("").to_string();
    if execution.is_empty() {
        let (to, why) = (CommandState::Uncertain, "NO_EXECUTION_NAMED");
        settle(state, command_id, to, why, &Value::Null, &response).await;
        return (StatusCode::CREATED, Json(public_view(response)));
    }
    remember_execution(state, &execution, command_id, principal);
    let instance = response["executor_instance_id"].as_str().unwrap_or("");
    if let Err(e) = journal
        .command_settle(
            command_id,
            CommandState::Applied,
            "",
            &Value::Null,
            instance,
            &execution,
        )
        .await
    {
        // The process runs and the Executor ledger names it: it is found again by the command id.
        eprintln!("[agent-hq-server] acknowledgement of {command_id} not stored: {e}");
    }
    mirror_new_events(state, &execution).await;
    if state.drop_spawn_ack {
        // Deterministic lost-ACK injection (T09): the dispatch already happened durably; the
        // client must reconcile by command_id, never resend.
        return refuse(
            StatusCode::BAD_GATEWAY,
            "ACK_LOST",
            "simulated lost acknowledgement",
        );
    }
    let mut out = response;
    out["permission_revision"] = json!(current_revision(state, &execution));
    out["command_id"] = json!(command_id);
    (StatusCode::CREATED, Json(public_view(out)))
}

async fn authorize_session(
    state: &AppState,
    headers: &HeaderMap,
    session_id: &str,
    mutating: bool,
) -> Result<String, (StatusCode, Value)> {
    let (principal, via_cookie) = authenticate_request(state, headers).await?;
    if mutating {
        require_csrf(headers, via_cookie)?;
    }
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
            // A grant is for reading: it never lets anybody command somebody else's execution.
            if !mutating && can_read(state, &principal, session_id) {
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

/// The command that started a plain execution ends with it. (That of a session attempt is settled
/// with the attempt.)
async fn follow_execution(state: &AppState, session_id: &str, response: &Value) {
    let Some(journal) = &state.journal else {
        return;
    };
    let phase = response["phase"].as_str().unwrap_or("");
    let to = match phase {
        "COMPLETED" | "CANCELLED" => CommandState::Completed,
        "FAILED" => CommandState::Failed,
        _ => return,
    };
    if let Ok(Some(c)) = journal.command_of_execution(session_id).await {
        if !c.is_session_command() && !c.command_state().is_final() {
            settle(state, &c.command_id, to, phase, &Value::Null, response).await;
        }
    }
}

async fn query_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
) -> (StatusCode, Json<Value>) {
    if let Err(e) = authorize_session(&state, &headers, &session_id, false).await {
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
                follow_execution(&state, &session_id, &response).await;
                let mut out = response.clone();
                if let Some(obj) = out.as_object_mut() {
                    obj.insert(
                        "permission_revision".to_string(),
                        json!(current_revision(&state, &session_id)),
                    );
                }
                (StatusCode::OK, Json(public_view(out)))
            }
        }
        Err(message) => (StatusCode::BAD_GATEWAY, Json(json!({"error": message}))),
    }
}

async fn query_by_command(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(command_id): Path<String>,
) -> (StatusCode, Json<Value>) {
    let (principal, _via_cookie) = match authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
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
    let intent = match journal.command(&command_id).await {
        Ok(Some(intent)) => intent,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "unknown command_id", "error_code": "NOT_FOUND"})),
            )
        }
        Err(e) => return sessions_api::journal_failure(e),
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
                "command": command_view(&intent),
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
                        "command": command_view(&intent),
                    })),
                )
            } else {
                let mut out = response.clone();
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("command_id".to_string(), json!(command_id));
                    obj.insert("command".to_string(), command_view(&intent));
                }
                (StatusCode::OK, Json(public_view(out)))
            }
        }
        Err(message) => (StatusCode::BAD_GATEWAY, Json(json!({"error": message}))),
    }
}

async fn cancel_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    body: Option<Json<CancelRequest>>,
) -> (StatusCode, Json<Value>) {
    let principal = match authorize_session(&state, &headers, &session_id, true).await {
        Ok(p) => p,
        Err(e) => return auth_error(e),
    };
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let payload = json!({"grace_ms": req.grace_ms.unwrap_or(2000)});
    let kind = CommandKind::ExecutionStop;
    let key = req.idempotency_key;
    detached(execution_command(
        state, principal, session_id, kind, payload, key,
    ))
    .await
}

async fn input_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    Json(req): Json<InputRequest>,
) -> (StatusCode, Json<Value>) {
    let principal = match authorize_session(&state, &headers, &session_id, true).await {
        Ok(p) => p,
        Err(e) => return auth_error(e),
    };
    if req.data.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "data is required"})),
        );
    }
    let payload = json!({"data": req.data});
    let kind = CommandKind::ExecutionInput;
    let key = req.idempotency_key;
    detached(execution_command(
        state, principal, session_id, kind, payload, key,
    ))
    .await
}

/// Input to, or stop of, an execution of the E02 routes, through the command ledger.
async fn execution_command(
    state: AppState,
    principal: String,
    execution: String,
    kind: CommandKind,
    payload: Value,
    key: Option<String>,
) -> (StatusCode, Json<Value>) {
    let Some(journal) = state.journal.clone() else {
        return no_journal();
    };
    match journal.command_of_execution(&execution).await {
        // Otherwise this would be a way around the session's own rules for decisions and stops.
        Ok(Some(c)) if c.is_session_command() => {
            return sessions_api::err(
                StatusCode::CONFLICT,
                "USE_SESSIONS_API",
                "this execution belongs to a session; use /sessions/{id}",
            )
        }
        Ok(_) => {}
        Err(e) => return sessions_api::journal_failure(e),
    }
    // Without a stated key every request is a command of its own.
    let key = key.unwrap_or_else(|| random_hex(12));
    if !sessions_api::valid_request_id(&key) {
        return sessions_api::err(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST_ID",
            "idempotency_key must be 8-64 chars [A-Za-z0-9_-]",
        );
    }
    let id = format!("{}:{execution}:{key}", kind.as_str());
    let digest = if kind == CommandKind::ExecutionInput {
        input_digest(&execution, payload["data"].as_str().unwrap_or(""))
    } else {
        command_digest(kind, &[&execution, &payload.to_string()])
    };
    let command = NewCommand {
        command_id: &id,
        kind,
        principal: &principal,
        request_id: &key,
        hq_session_id: "",
        attempt_id: "",
        workspace_id: "",
        target: &execution,
        seq: 1,
        digest: &digest,
    };
    let unsent = match journal.put_command(&command).await {
        Ok(Ok(_)) => true,
        Ok(Err(earlier)) => {
            if let Err(e) = same_command(&earlier, &command) {
                return e;
            }
            earlier.command_state() == CommandState::Accepted
        }
        Err(e) => return sessions_api::registry_failure(&e),
    };
    let message = json!({
        "type": if kind == CommandKind::ExecutionStop { "CancelRequest" } else { "InputRequest" },
        "session_id": execution,
        "payload": payload,
    });
    let sent = if unsent {
        send_once(&state, &id, message).await
    } else {
        Sent::NotMine // sent before: look it up, whether or not an Executor can be reached now
    };
    match sent {
        Sent::Answered(response) => {
            let ended = response["already_ended"] == true;
            settle_by_effect(&state, &id, &Value::Null, &response).await;
            if response.get("error_code").is_some() {
                return ipc_error_status(&response);
            }
            if kind == CommandKind::ExecutionStop && !ended {
                mirror_new_events(&state, &execution).await;
            }
            follow_execution(&state, &execution, &response).await;
            (StatusCode::OK, Json(public_view(response)))
        }
        Sent::NoAnswer(m) => {
            let (to, why) = (CommandState::Uncertain, "NO_ANSWER");
            settle(&state, &id, to, why, &Value::Null, &Value::Null).await;
            spawn_resolver(state.clone(), id);
            sessions_api::err(StatusCode::BAD_GATEWAY, "COMMAND_UNCERTAIN", &m)
        }
        Sent::Unreachable(m) => match journal.command(&id).await {
            // The same request arrived twice at once and the other one sent it.
            Ok(Some(c)) if c.command_state() != CommandState::Accepted => command_problem(&c),
            _ => sessions_api::err(StatusCode::BAD_GATEWAY, "EXECUTOR_UNREACHABLE", &m),
        },
        Sent::NotRecorded(e) => {
            spawn_resolver(state.clone(), id);
            e
        }
        Sent::NotMine => match joined(&state, &id).await {
            Ok(c) if c.command_state() == CommandState::Completed => (
                StatusCode::OK,
                Json(json!({"ok": true, "replayed": true, "command": command_view(&c)})),
            ),
            Ok(c) => command_problem(&c),
            Err(e) => e,
        },
    }
}

fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').next().unwrap_or("local").trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "local".to_string())
}

fn session_cookie(token: &str, max_age_secs: i64) -> String {
    let secure = std::env::var("AHQ_COOKIE_SECURE")
        .map(|v| v == "1")
        .unwrap_or(false);
    format!(
        "ahq_session={token}; HttpOnly; Path=/; SameSite=Lax; Max-Age={max_age_secs}{}",
        if secure { "; Secure" } else { "" }
    )
}

const SESSION_TTL_MS: i64 = 24 * 60 * 60 * 1000;

async fn login_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Response {
    let Some(journal) = &state.journal else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "journal unavailable", "error_code": "JOURNAL_UNAVAILABLE"})),
        )
            .into_response();
    };
    let rate_key = format!("{}|{}", client_ip(&headers), req.principal);
    if login_rate_exceeded(&state, &rate_key) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": "too many login attempts", "error_code": "RATE_LIMITED"})),
        )
            .into_response();
    }
    let user =
        match journal.get_user(&req.principal).await {
            Ok(user) => user,
            // An unreachable database says nothing about the password.
            Err(_) => return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({"error": "journal unavailable", "error_code": "JOURNAL_UNAVAILABLE"})),
            )
                .into_response(),
        };
    let verified = match &user {
        Some(u) => verify_password(&req.password, &u.password_hash),
        None => false,
    };
    if !verified {
        record_login_failure(&state, &rate_key);
        return (
            StatusCode::UNAUTHORIZED,
            Json(
                json!({"error": "invalid principal or password", "error_code": "UNAUTHENTICATED"}),
            ),
        )
            .into_response();
    }
    clear_login_failures(&state, &rate_key);
    enforce_stored_revocations(&state).await;
    if is_revoked(&state, &req.principal) {
        let (status, body) = revoked_answer();
        return (status, Json(body)).into_response();
    }
    let principal = req.principal.clone();
    // Rotation: revoke any previous sessions for this principal.
    let _ = journal.revoke_user_sessions(&principal).await;
    let token = random_hex(32);
    let expires_ms = now_ms() as i64 + SESSION_TTL_MS;
    if let Err(err) = journal
        .create_session(&sha256_hex(&token), &principal, expires_ms)
        .await
    {
        eprintln!("[agent-hq-server] create_session failed: {err}");
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": "session store unavailable"})),
        )
            .into_response();
    }
    let mut response =
        Json(json!({"principal": principal, "expires_ms": expires_ms})).into_response();
    if let Ok(value) = HeaderValue::from_str(&session_cookie(&token, SESSION_TTL_MS / 1000)) {
        response.headers_mut().insert("set-cookie", value);
    }
    response
}

async fn logout_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let (_principal, via_cookie) = match authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
        Err(e) => return (e.0, Json(e.1)).into_response(),
    };
    if via_cookie {
        if let Some(token) = cookie_token(&headers) {
            if let Some(journal) = &state.journal {
                let _ = journal.revoke_session_by_hash(&sha256_hex(&token)).await;
            }
        }
    }
    let mut response = Json(json!({"logged_out": true})).into_response();
    if let Ok(value) = HeaderValue::from_str(&session_cookie("", 0)) {
        response.headers_mut().insert("set-cookie", value);
    }
    response
}

async fn me_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    let (principal, _via_cookie) = match authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
        Err(e) => return auth_error(e),
    };
    let mut workspace_id = Value::Null;
    if let Some(journal) = &state.journal {
        if let Ok(Some(selected)) = journal.get_selection(&principal).await {
            workspace_id = json!(selected);
        }
    }
    (
        StatusCode::OK,
        Json(json!({"principal": principal, "workspace_id": workspace_id})),
    )
}

async fn list_workspaces_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    let (principal, _via_cookie) = match authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
        Err(e) => return auth_error(e),
    };
    let Some(journal) = &state.journal else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "journal unavailable", "error_code": "JOURNAL_UNAVAILABLE"})),
        );
    };
    match journal.list_workspaces(&principal).await {
        Ok(rows) => {
            let items: Vec<Value> = rows
                .iter()
                .map(|w| json!({"id": w.rid, "name": w.name, "canonical_path": w.canonical_path}))
                .collect();
            (StatusCode::OK, Json(json!({"workspaces": items})))
        }
        Err(message) => (StatusCode::BAD_GATEWAY, Json(json!({"error": message}))),
    }
}

async fn register_workspace_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RegisterWorkspaceRequest>,
) -> (StatusCode, Json<Value>) {
    let (principal, via_cookie) = match authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
        Err(e) => return auth_error(e),
    };
    if let Err(e) = require_csrf(&headers, via_cookie) {
        return auth_error(e);
    }
    if is_revoked(&state, &principal) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "principal revoked", "error_code": "REVOKED"})),
        );
    }
    let name = req.name.trim().to_string();
    let single_component = !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0');
    if !single_component {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                json!({"error": "name must be a single relative directory name", "error_code": "INVALID_WORKSPACE_NAME"}),
            ),
        );
    }
    let Some(root) = state.workspace_root.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(
                json!({"error": "workspace root not configured", "error_code": "WORKSPACE_ROOT_NOT_CONFIGURED"}),
            ),
        );
    };
    let candidate = root.join(&name);
    let canonical = match std::fs::canonicalize(&candidate) {
        Ok(path) => path,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(
                    json!({"error": "workspace directory does not exist under the configured root", "error_code": "WORKSPACE_NOT_FOUND"}),
                ),
            )
        }
    };
    if !canonical.is_dir() || canonical == root || !canonical.starts_with(&root) {
        return (
            StatusCode::FORBIDDEN,
            Json(
                json!({"error": "workspace is outside the configured root", "error_code": "WORKSPACE_OUTSIDE_ROOT"}),
            ),
        );
    }
    let Some(journal) = &state.journal else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "journal unavailable", "error_code": "JOURNAL_UNAVAILABLE"})),
        );
    };
    let rid = random_hex(8);
    let canonical_path = canonical.to_string_lossy().into_owned();
    match journal
        .create_workspace(&rid, &principal, &name, &canonical_path)
        .await
    {
        Ok(()) => (
            StatusCode::CREATED,
            Json(json!({"id": rid, "name": name, "canonical_path": canonical_path})),
        ),
        Err(message) if message.contains("already") => (
            StatusCode::CONFLICT,
            Json(
                json!({"error": "workspace already registered for this principal", "error_code": "WORKSPACE_EXISTS"}),
            ),
        ),
        Err(message) => (StatusCode::BAD_GATEWAY, Json(json!({"error": message}))),
    }
}

async fn select_workspace_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SelectWorkspaceRequest>,
) -> (StatusCode, Json<Value>) {
    let (principal, via_cookie) = match authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
        Err(e) => return auth_error(e),
    };
    if let Err(e) = require_csrf(&headers, via_cookie) {
        return auth_error(e);
    }
    let Some(journal) = &state.journal else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "journal unavailable", "error_code": "JOURNAL_UNAVAILABLE"})),
        );
    };
    match journal.get_workspace(&req.workspace_id).await {
        Ok(Some(workspace)) => {
            if workspace.owner_principal != principal {
                return (
                    StatusCode::FORBIDDEN,
                    Json(
                        json!({"error": "workspace owned by another principal", "error_code": "FORBIDDEN"}),
                    ),
                );
            }
            match journal.set_selection(&principal, &req.workspace_id).await {
                Ok(()) => (
                    StatusCode::OK,
                    Json(json!({
                        "workspace_id": req.workspace_id,
                        "canonical_path": workspace.canonical_path,
                    })),
                ),
                Err(message) => (StatusCode::BAD_GATEWAY, Json(json!({"error": message}))),
            }
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "unknown workspace_id", "error_code": "NOT_FOUND"})),
        ),
        Err(message) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": message.to_string()})),
        ),
    }
}

async fn agent_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    let (principal, _via_cookie) = match authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
        Err(e) => return auth_error(e),
    };
    let Some(journal) = &state.journal else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "journal unavailable", "error_code": "JOURNAL_UNAVAILABLE"})),
        );
    };
    match journal.get_profile(&principal).await {
        Ok(Some(profile)) => {
            let routing: Value = serde_json::from_str(&profile.routing_json).unwrap_or(Value::Null);
            (
                StatusCode::OK,
                Json(json!({
                    "principal": profile.principal,
                    "display_name": profile.display_name,
                    "routing": routing,
                    "revision": profile.revision,
                    "provenance": profile.provenance,
                })),
            )
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no agent profile for principal", "error_code": "NOT_FOUND"})),
        ),
        Err(message) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": message.to_string()})),
        ),
    }
}

/// The accounts that must not all disappear, as far as they can log in at all. Where no owner is
/// configured it is the initial one.
async fn owners_who_can_log_in(state: &AppState) -> Result<Vec<String>, String> {
    let mut named: Vec<String> = state.admins.to_vec();
    if named.is_empty() {
        named.push("owner".into());
    }
    named.sort();
    named.dedup();
    let mut able = Vec::new();
    for p in named {
        let has_password = match &state.journal {
            Some(journal) => journal.get_user(&p).await?.is_some(),
            None => false,
        };
        // A token past its time is no way in.
        let has_token = state
            .tokens
            .get(&p)
            .is_some_and(|(_, expiry)| expiry.is_none_or(|at| now_ms() <= at));
        if has_password || has_token {
            able.push(p);
        }
    }
    Ok(able)
}

fn last_owner() -> (StatusCode, Json<Value>) {
    (
        StatusCode::CONFLICT,
        Json(json!({
            "error": "this is the last owner who can log in; nothing was changed",
            "error_code": "LAST_OWNER",
        })),
    )
}

fn not_stored(
    principal: &str,
    caller: &str,
    why: &str,
    refused: &str,
) -> (StatusCode, Json<Value>) {
    eprintln!("[agent-hq-server] revocation of {principal} by {caller} NOT STORED: {why}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": format!("{refused}; the decision was not stored, repeat it"),
            "error_code": "REVOCATION_NOT_STORED",
        })),
    )
}

/// What is stored as revoked is refused, whether or not this process took the decision itself: an
/// answer can be lost, or the Control Plane stopped between storing and acting. A store that cannot
/// be read changes nothing that is already refused.
async fn enforce_stored_revocations(state: &AppState) {
    let Some(journal) = &state.journal else {
        return;
    };
    let Ok(stored) = journal.revocations().await else {
        return;
    };
    for r in stored {
        if is_revoked(state, &r.principal) {
            continue;
        }
        refuse_from_now(state, &r.principal);
        if let Err(e) = journal.revoke_principal(&r.principal, 2).await {
            eprintln!(
                "[agent-hq-server] executor grants of {} not revoked: {e}",
                r.principal
            );
        }
    }
}

/// Refuse the account in this process and end what was granted to it here.
fn refuse_from_now(state: &AppState, principal: &str) -> usize {
    state
        .revoked
        .lock()
        .expect("revoked mutex poisoned")
        .insert(principal.to_string());
    let mut bumped = 0;
    let mut revisions = state.revisions.lock().expect("revisions mutex poisoned");
    let owners = state.owners.lock().expect("owners mutex poisoned");
    for (session_id, owner) in owners.iter() {
        if *owner == principal {
            *revisions.entry(session_id.clone()).or_insert(1) += 1;
            bumped += 1;
        }
    }
    bumped
}

/// Revoke an account: one's own, or as an owner. The last owner cannot be revoked. A caller who
/// goes away does not stop it halfway: what is stored is also enforced.
async fn admin_revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RevokeRequest>,
) -> (StatusCode, Json<Value>) {
    commands_api::detached(admin_revoke_now(state, headers, req)).await
}

async fn admin_revoke_now(
    state: AppState,
    headers: HeaderMap,
    req: RevokeRequest,
) -> (StatusCode, Json<Value>) {
    let caller = match authenticate_caller(&state, &headers).await {
        Ok(p) => p,
        Err(e) => return auth_error(e),
    };
    if caller != req.principal && !state.admins.contains(&caller) {
        return forbidden("only an owner revokes another account");
    }
    let _one = state.revoking.lock().await;
    if is_revoked(&state, &caller) && caller != req.principal {
        return auth_error(revoked_answer());
    }
    let owners = match owners_who_can_log_in(&state).await {
        Ok(owners) => owners,
        Err(e) => return not_stored(&req.principal, &caller, &e, "nothing was changed"),
    };
    let an_owner = owners.contains(&req.principal);
    // Anyone else is refused from this moment, whether or not it can be stored. An owner is not
    // before it is known that another one remains.
    let bumped = if an_owner {
        0
    } else {
        refuse_from_now(&state, &req.principal)
    };
    if let Some(journal) = &state.journal {
        let refused = if an_owner {
            "nothing was changed"
        } else {
            "access is refused now"
        };
        match journal
            .store_revocation(&req.principal, &caller, now_ms() as i64, &owners)
            .await
        {
            Ok(Decision::Stored) => {}
            Ok(Decision::LastOwner) => return last_owner(),
            Ok(Decision::CallerRevoked) => return auth_error(revoked_answer()),
            // A write that timed out may still have happened: asked, not assumed.
            Err(e) => match journal.revocations().await {
                Ok(all) if all.iter().any(|r| r.principal == req.principal) => {}
                Ok(_) => return not_stored(&req.principal, &caller, &format!("{e:?}"), refused),
                Err(_) => {
                    let refused = if an_owner {
                        "whether it was stored is unknown, look at the revocations"
                    } else {
                        refused
                    };
                    return not_stored(&req.principal, &caller, &format!("{e:?}"), refused);
                }
            },
        }
    } else if an_owner
        && owners
            .iter()
            .all(|o| *o == req.principal || is_revoked(&state, o))
    {
        return last_owner();
    }
    let bumped = if an_owner {
        refuse_from_now(&state, &req.principal)
    } else {
        bumped
    };
    if let Some(journal) = &state.journal {
        if let Err(e) = journal.revoke_principal(&req.principal, 2).await {
            return not_stored(&req.principal, &caller, &e, "access is refused now");
        }
    }
    eprintln!(
        "[agent-hq-server] access of {} revoked by {caller}",
        req.principal
    );
    (
        StatusCode::OK,
        Json(json!({"revoked": req.principal, "sessions_bumped": bumped})),
    )
}

/// Who was revoked, by whom and when: for the operator only.
async fn admin_revocations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    let (caller, _) = match authenticate_request(&state, &headers).await {
        Ok(p) => p,
        Err(e) => return auth_error(e),
    };
    if !state.admins.contains(&caller) {
        return forbidden("only an owner reads the revocations");
    }
    let rows = match &state.journal {
        Some(journal) => journal.revocations().await,
        None => Ok(Vec::new()),
    };
    match rows {
        Ok(rows) => (StatusCode::OK, Json(json!({"revocations": rows}))),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "journal unavailable", "error_code": "JOURNAL_UNAVAILABLE"})),
        ),
    }
}

/// Who is asking for a change: logged in, not revoked, and (with a cookie) from our own pages.
async fn authenticate_caller(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<String, (StatusCode, Value)> {
    let (principal, via_cookie) = authenticate_request(state, headers).await?;
    require_csrf(headers, via_cookie)?;
    if is_revoked(state, &principal) {
        return Err((
            StatusCode::FORBIDDEN,
            json!({"error": "principal revoked", "error_code": "REVOKED"}),
        ));
    }
    Ok(principal)
}

fn forbidden(message: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::FORBIDDEN,
        Json(json!({"error": message, "error_code": "FORBIDDEN"})),
    )
}

/// Let somebody read an execution: only its owner can.
async fn admin_grant(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<GrantRequest>,
) -> (StatusCode, Json<Value>) {
    let caller = match authenticate_caller(&state, &headers).await {
        Ok(p) => p,
        Err(e) => return auth_error(e),
    };
    if resolve_owner(&state, &req.session_id).await != Some(caller) {
        return forbidden("only the owner of an execution can grant access to it");
    }
    state
        .grants
        .lock()
        .expect("grants mutex poisoned")
        .entry(req.session_id.clone())
        .or_default()
        .insert(req.principal.clone());
    (
        StatusCode::OK,
        Json(json!({"granted": req.principal, "session_id": req.session_id})),
    )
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

async fn tell_changes(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let writes = request.method() != axum::http::Method::GET;
    let response = next.run(request).await;
    if writes {
        app_stream::changed();
    }
    response
}

/// Everything the caller has, pushed as it changes. Same login and origin rules as `/ws`.
async fn workspace_ws_handler(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Response {
    let (principal, via_cookie) = match authenticate_request(&state, &headers).await {
        Ok(pair) => pair,
        Err(e) => return (e.0, Json(e.1)).into_response(),
    };
    if via_cookie && !origin_ok(&headers) {
        return sessions_api::err(
            StatusCode::FORBIDDEN,
            "CSRF_FAILED",
            "cross-origin websocket rejected",
        )
        .into_response();
    }
    if state.journal.is_none() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    ws.on_upgrade(move |socket| app_stream::serve(socket, state, headers, principal))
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
    let (principal, via_cookie) = match authenticate_request(&state, &effective_headers).await {
        Ok(pair) => pair,
        Err(e) => return (e.0, Json(e.1)).into_response(),
    };
    if via_cookie && !origin_ok(&effective_headers) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "cross-origin websocket rejected", "error_code": "CSRF_FAILED"})),
        )
            .into_response();
    }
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
            v.get("phase")
                .and_then(|p| p.as_str())
                .unwrap_or("UNKNOWN")
                .to_string(),
            v.get("output_tail")
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_string(),
            v.get("opencode_session_id").cloned().unwrap_or(Value::Null),
            v.get("head_seq").and_then(|s| s.as_u64()).unwrap_or(0),
        ),
        Err(_) => ("UNKNOWN".to_string(), String::new(), Value::Null, 0),
    };
    let feed_probe = executor_feed(&state, &session_id, 0, 1).await;
    let (oldest_seq, feed_head) = match &feed_probe {
        Ok(v) => (
            v.get("oldest_seq").and_then(|s| s.as_u64()).unwrap_or(0),
            v.get("head_seq")
                .and_then(|s| s.as_u64())
                .unwrap_or(head_seq),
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
        let mut misses = 0u32;
        // A stream that starts normally carries no such frame.
        let mut told = (Link::Responsive, String::new());
        loop {
            let seen = executor_seen(&poller_state);
            let now = (seen.link, seen.instance_id.clone());
            let news = told.0 != now.0 || (!told.1.is_empty() && told.1 != now.1);
            let frame = json!({"kind": "lifecycle", "executor": seen.view()});
            // What did not fit into the queue is said again.
            if !news || seen.link == Link::Unknown || tx.try_send(frame.to_string()).is_ok() {
                told = now;
            }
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
                    misses = 0;
                    let head = feed
                        .get("head_seq")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(poller_cursor);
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
                                    tx.send(
                                        json!({"kind": "gap", "dropped_events": dropped})
                                            .to_string(),
                                    ),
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
                        let seq = event
                            .get("stream_seq")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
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
                                        tx.send(
                                            json!({"kind": "gap", "dropped_events": dropped + 1})
                                                .to_string(),
                                        ),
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
                        // Blocking-with-timeout send: the marker must
                        // enter the FIFO before any later event, or the
                        // client can never learn a gap occurred.
                        let gap_msg = json!({"kind": "gap", "dropped_events": dropped}).to_string();
                        if tokio::time::timeout(Duration::from_millis(250), tx.send(gap_msg))
                            .await
                            .map(|r| r.is_ok())
                            .unwrap_or(false)
                        {
                            dropped = 0;
                        }
                    }
                    mirror_new_events(&poller_state, &poller_session).await;
                }
                Err(_) => {
                    misses = misses.saturating_add(1);
                    let pause = retry_pause_ms(misses).min(2_000);
                    let _ = tokio::time::timeout(
                        Duration::from_millis(pause),
                        poller_state.executor_back.notified(),
                    )
                    .await;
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
    let starttime = procfs::read_stat(pid)
        .map(|info| info.starttime)
        .unwrap_or(0);
    let content =
        format!("principal={PRINCIPAL}\nuid={uid}\npid={pid}\nstarttime={starttime}\ncgroup=\n");
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, &content)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn http_probe(args: &[String]) -> i32 {
    let port: u16 = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(18080);
    let method = args.get(3).cloned().unwrap_or_else(|| "GET".to_string());
    let path = args
        .get(4)
        .cloned()
        .unwrap_or_else(|| "/healthz".to_string());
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
    std::env::var(name)
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(fallback))
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("http-probe") {
        std::process::exit(http_probe(&args));
    }
    let socket_dir = env_path("POC01_SOCKET_DIR", "/tmp/agent-hq-poc01-ipc");
    let socket_path = socket_dir.join("executor.sock");
    let identity_file = env_path("POC01_CP_IDENTITY_FILE", "/tmp/agent-hq-poc01-cp.identity");
    let port: u16 = std::env::var("POC01_HTTP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(18080);

    if let Err(err) = write_identity_pin(&identity_file) {
        eprintln!("[agent-hq-server] failed to write identity pin: {err}");
        std::process::exit(1);
    }

    fn env_any(names: &[&str]) -> Option<String> {
        names.iter().find_map(|name| std::env::var(name).ok())
    }
    let tokens_spec = env_any(&["AHQ_TOKENS", "POC07_TOKENS"]).unwrap_or_default();
    let tokens = Arc::new(parse_tokens(&tokens_spec));
    if tokens.is_empty() {
        eprintln!("[agent-hq-server] WARNING: static tokens empty; cookie-session auth only");
    }

    let journal: Option<Arc<Journal>> = match env_any(&["AHQ_SURREAL_URL", "POC07_SURREAL_URL"]) {
        Some(url) if !url.is_empty() => {
            let ns = env_any(&["AHQ_SURREAL_NS", "POC07_SURREAL_NS"])
                .unwrap_or_else(|| "poc07ns".to_string());
            let db = env_any(&["AHQ_SURREAL_DB", "POC07_SURREAL_DB"])
                .unwrap_or_else(|| "poc07".to_string());
            let user = env_any(&["AHQ_SURREAL_USER", "POC07_SURREAL_USER"])
                .unwrap_or_else(|| "root".to_string());
            let pass = env_any(&["AHQ_SURREAL_PASS", "POC07_SURREAL_PASS"]).unwrap_or_default();
            match Journal::connect(&url, &ns, &db, &user, &pass).await {
                Ok(journal) => {
                    if let Err(err) = journal.migrate().await {
                        eprintln!("[agent-hq-server] journal migration failed: {err}");
                        std::process::exit(1);
                    }
                    // E02-T4 fail-closed initial-owner provisioning: only
                    // from an operator-supplied env password, hashed at
                    // once; no default credential is ever created.
                    match journal.count_users().await {
                        Ok(0) => {
                            let password = env_any(&["AHQ_INITIAL_OWNER_PASSWORD"]);
                            match password.filter(|p| !p.is_empty()) {
                                Some(password) => {
                                    let principal = env_any(&["AHQ_INITIAL_OWNER_PRINCIPAL"])
                                        .unwrap_or_else(|| "owner".to_string());
                                    match hash_password(&password) {
                                        Ok(hash) => {
                                            let _ = journal.create_user(&principal, &hash).await;
                                            let _ = journal
                                                .create_profile_if_absent(
                                                    &principal,
                                                    &principal,
                                                    "{\"mode\":\"default\"}",
                                                    "initial-provisioning",
                                                )
                                                .await;
                                            eprintln!("[agent-hq-server] initial owner provisioned principal={principal}");
                                        }
                                        Err(err) => {
                                            eprintln!("[agent-hq-server] initial owner hashing failed: {err}");
                                            std::process::exit(1);
                                        }
                                    }
                                }
                                None => {
                                    eprintln!("[agent-hq-server] FATAL: no users exist and AHQ_INITIAL_OWNER_PASSWORD is unset; refusing to start with a default credential");
                                    std::process::exit(1);
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(err) => {
                            eprintln!("[agent-hq-server] user count failed: {err}");
                            std::process::exit(1);
                        }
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

    // Fail closed: a Control Plane that cannot read who was revoked serves nobody.
    let revoked: HashSet<String> = match &journal {
        Some(journal) => match journal.revocations().await {
            Ok(rows) => rows.into_iter().map(|r| r.principal).collect(),
            Err(err) => {
                eprintln!("[agent-hq-server] revocations cannot be read: {err}");
                std::process::exit(1);
            }
        },
        None => HashSet::new(),
    };

    let workspace_root: Option<PathBuf> = match env_any(&[
        "AHQ_WORKSPACE_ROOT",
        "POC07_WORKSPACE_ROOT",
    ]) {
        Some(raw) if !raw.is_empty() => match std::fs::canonicalize(&raw) {
            Ok(path) if path.is_dir() => Some(path),
            _ => {
                eprintln!("[agent-hq-server] WARNING: workspace root {raw} is not an existing directory; workspace endpoints will 503");
                None
            }
        },
        _ => None,
    };

    let queue_cap: usize = env_any(&["AHQ_QUEUE_CAP", "POC07_QUEUE_CAP"])
        .and_then(|v| v.parse().ok())
        .unwrap_or(64);
    let limit = |name: &str, fallback: u64| {
        let ms = env_any(&[name]).and_then(|v| v.parse::<u64>().ok());
        Duration::from_millis(ms.unwrap_or(fallback).clamp(500, 300_000))
    };
    let state = AppState {
        query_timeout: limit("AHQ_EXECUTOR_QUERY_TIMEOUT_MS", 15_000),
        // A stop may take its grace period and a clean-up.
        command_timeout: limit("AHQ_EXECUTOR_COMMAND_TIMEOUT_MS", 60_000),
        heartbeat_every: Duration::from_millis(
            env_any(&["AHQ_EXECUTOR_HEARTBEAT_MS"])
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(10_000)
                .clamp(500, 60_000),
        ),
        heartbeat_timeout: Duration::from_millis(
            env_any(&["AHQ_EXECUTOR_HEARTBEAT_TIMEOUT_MS"])
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(3_000)
                .clamp(200, 30_000),
        ),
        executor: Arc::default(),
        executor_back: Arc::default(),
        attention_grace: Duration::from_millis(
            env_any(&["AHQ_ATTENTION_GRACE_MS"])
                .and_then(|v| v.parse().ok())
                .unwrap_or(30_000),
        ),
        quota_backoff_ms: env_any(&["AHQ_QUOTA_BACKOFF_MS"])
            .and_then(|v| v.parse().ok())
            .unwrap_or(agent_hq_backend::quota::BACKOFF_MS),
        queue_backoff_ms: env_any(&["AHQ_QUEUE_BACKOFF_MS"])
            .and_then(|v| v.parse().ok())
            .unwrap_or(2000)
            .clamp(100, 30_000),
        queue_paused: env_any(&["AHQ_QUEUE_PAUSED"]).is_some_and(|v| v == "1"),
        admins: Arc::new(
            env_any(&["AHQ_INITIAL_OWNER_PRINCIPAL"])
                .into_iter()
                .chain(
                    env_any(&["AHQ_OWNER_PRINCIPALS"])
                        .unwrap_or_default()
                        .split(',')
                        .map(String::from),
                )
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
        ),
        revoking: Arc::default(),
        socket_path,
        counter: Arc::new(AtomicU64::new(1)),
        registry: Arc::new(Mutex::new(HashMap::new())),
        owners: Arc::new(Mutex::new(HashMap::new())),
        grants: Arc::new(Mutex::new(HashMap::new())),
        revisions: Arc::new(Mutex::new(HashMap::new())),
        revoked: Arc::new(Mutex::new(revoked)),
        tokens,
        journal,
        queue_cap,
        drop_spawn_ack: env_any(&["AHQ_DROP_SPAWN_ACK", "POC07_DROP_SPAWN_ACK"])
            .map(|v| v == "1")
            .unwrap_or(false),
        subscribers: Arc::new(AtomicUsize::new(0)),
        dropped_total: Arc::new(AtomicU64::new(0)),
        mirror_cursors: Arc::new(Mutex::new(HashMap::new())),
        workspace_root,
        login_attempts: Arc::new(Mutex::new(HashMap::new())),
    };
    spawn_heartbeat(state.clone());
    // First of all: what was let go and never sent goes back to its place.
    app_stream::spawn_publisher(state.clone());
    queue_api::spawn_scheduler(state.clone()).await;
    // Nothing is confirmed yet: what was asked before is offered again once the runtime says so.
    if let Some(journal) = &state.journal {
        if let Err(e) = journal.distrust_all_attention().await {
            eprintln!("[agent-hq-server] attention: {e}");
        }
    }
    sessions_api::reconcile_open_attempts_on_start(&state).await;
    commands_api::resolve_open_commands_on_start(&state).await;
    let stopping = state.clone();
    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/diagnostics", get(diagnostics))
        .route("/executor/status", get(executor_status))
        .route("/resources", get(sessions_api::get_resources))
        .route("/executions", post(create_execution))
        .route("/executions/by-command/{command_id}", get(query_by_command))
        .route("/executions/{id}", get(query_execution))
        .route("/executions/{id}/cancel", post(cancel_execution))
        .route("/executions/{id}/input", post(input_execution))
        .route("/admin/revoke", post(admin_revoke))
        .route("/admin/revocations", get(admin_revocations))
        .route("/admin/grant", post(admin_grant))
        .route("/auth/login", post(login_handler))
        .route("/auth/logout", post(logout_handler))
        .route("/me", get(me_handler))
        .route(
            "/workspaces",
            get(list_workspaces_handler).post(register_workspace_handler),
        )
        .route("/me/workspace", put(select_workspace_handler))
        .route("/agent-profile", get(agent_profile_handler))
        .route("/ws", get(ws_handler))
        .route("/ws/workspace", get(workspace_ws_handler))
        .route(
            "/sessions",
            get(sessions_api::list_sessions).post(sessions_api::create_session),
        )
        .route("/requests/{id}", get(sessions_api::find_request))
        .route("/sessions/{sid}/continuity", get(continuity_api::get))
        .route("/sessions/{sid}/recovery", post(continuity_api::act))
        .route("/attention", get(attention_api::list))
        .route("/attention/{id}", get(attention_api::get))
        .route(
            "/attention/{id}/acknowledge",
            post(attention_api::acknowledge),
        )
        .route("/attention/{id}/respond", post(attention_api::respond))
        .route("/sessions/{id}", get(sessions_api::get_session))
        .route("/sessions/{id}/commands", get(sessions_api::list_commands))
        .route("/sessions/{id}/messages", post(sessions_api::post_message))
        .route("/sessions/{id}/cancel", post(sessions_api::cancel_session))
        .route(
            "/sessions/{id}/permissions/{rid}/reply",
            post(sessions_api::reply_permission),
        )
        // Whatever a request changed is told to the browsers at once (E05.02).
        .layer(axum::middleware::from_fn(tell_changes))
        .with_state(state);
    // Loopback by default. AHQ_BIND_ADDR exists only so the disposable acceptance container can be
    // reached over its private bridge address; nothing is ever published to the host interface.
    let bind_ip: std::net::IpAddr = env_any(&["AHQ_BIND_ADDR"])
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::net::IpAddr::from([127, 0, 0, 1]));
    let addr = std::net::SocketAddr::from((bind_ip, port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind CP HTTP listener");
    eprintln!(
        "[agent-hq-server] listening http://{addr} pid={}",
        std::process::id()
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            use tokio::signal::unix::{signal, SignalKind};
            let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            continuity_api::take_all_open(&stopping).await;
        })
        .await
        .expect("serve");
}
