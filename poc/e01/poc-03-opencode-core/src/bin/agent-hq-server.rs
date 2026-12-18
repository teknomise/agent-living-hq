//! agent-hq-server (POC01.1): Control Plane.
//!
//! HTTP + WebSocket front (A04/A05 Axum patterns) over the authenticated
//! Executor IPC (A09 Option B). The CP holds **no** execution state of
//! its own beyond an in-memory session->key registry for WebSocket
//! broadcasting: after a CP restart it reconciles purely by querying
//! the Executor by session_id (T02), never by re-dispatching.
//!
//! On startup the CP atomically writes its identity pin file
//! (principal/uid/pid/starttime) that the Executor re-reads on every
//! IPC connection. Rewriting the pin on (re)start is the trusted
//! bootstrap that lets a restarted CP re-authenticate — the Executor
//! additionally verifies SO_PEERCRED pid/uid and /proc starttime and
//! pins the peer with a pidfd for the connection lifetime (A09).
//!
//! Subcommand `http-probe <port> <METHOD> <path> <body>` performs one
//! raw HTTP request and prints the response — used by the distinct-UID
//! runtime probe in the runbook.

use agent_hq_poc03::framing::{read_frame, write_frame};
use agent_hq_poc03::procfs;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    http::StatusCode,
    response::Response,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use tokio::net::UnixStream;

const PRINCIPAL: &str = "agent-hq-cp";

#[derive(Clone)]
struct AppState {
    socket_path: PathBuf,
    counter: Arc<AtomicU64>,
    registry: Arc<Mutex<HashMap<String, String>>>, // session_id -> idempotency_key
}

#[derive(Deserialize)]
struct SpawnRequest {
    fixture_mode: String,
    idempotency_key: String,
    // POC03 opencode mode fields (ignored for fixture modes).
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

fn request_id(counter: &AtomicU64) -> String {
    format!(
        "cp-{}-{}",
        std::process::id(),
        counter.fetch_add(1, Ordering::SeqCst)
    )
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

async fn healthz() -> Json<Value> {
    Json(json!({"status": "ok", "service": "agent-hq-server"}))
}

async fn create_execution(
    State(state): State<AppState>,
    Json(req): Json<SpawnRequest>,
) -> (StatusCode, Json<Value>) {
    if req.idempotency_key.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "idempotency_key is required"})),
        );
    }
    if !["echo", "hold", "descendant", "sleep", "opencode"].contains(&req.fixture_mode.as_str()) {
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
    let mut payload = serde_json::Map::new();
    payload.insert(
        "fixture_mode".to_string(),
        serde_json::Value::String(req.fixture_mode.clone()),
    );
    if let Some(prompt) = &req.prompt {
        payload.insert("prompt".to_string(), json!(prompt));
    }
    if let Some(model) = &req.model {
        payload.insert("model".to_string(), json!(model));
    }
    if let Some(native_session_id) = &req.native_session_id {
        payload.insert(
            "native_session_id".to_string(),
            json!(native_session_id),
        );
    }
    if let Some(workdir) = &req.workdir {
        payload.insert("workdir".to_string(), json!(workdir));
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
        "payload": Value::Object(payload),
    });
    match ipc_call(&state, request).await {
        Ok(response) => {
            if response.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                state
                    .registry
                    .lock()
                    .expect("registry mutex poisoned")
                    .insert(session_id, req.idempotency_key.clone());
                (StatusCode::CREATED, Json(response))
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

async fn query_execution(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> (StatusCode, Json<Value>) {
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
                (StatusCode::OK, Json(response))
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
    Path(session_id): Path<String>,
    body: Option<Json<CancelRequest>>,
) -> (StatusCode, Json<Value>) {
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
    Path(session_id): Path<String>,
    Json(req): Json<InputRequest>,
) -> (StatusCode, Json<Value>) {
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

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> Response {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(mut socket: WebSocket, state: AppState) {
    // Poll the Executor for every execution this CP instance spawned and
    // stream state changes + output deltas. After a CP restart the
    // registry is empty; reconciliation happens via HTTP QueryState
    // (T02) — the WS feed only covers executions spawned by this
    // incarnation (documented POC boundary).
    let mut last_seen: HashMap<String, (String, usize, u64)> = HashMap::new();
    loop {
        let ids: Vec<String> = state
            .registry
            .lock()
            .expect("registry mutex poisoned")
            .keys()
            .cloned()
            .collect();
        for session_id in &ids {
            let request = json!({
                "protocol_version": 1,
                "type": "QueryState",
                "session_id": session_id,
                "payload": {},
            });
            let Ok(response) = ipc_call(&state, request).await else {
                continue;
            };
            let phase = response
                .get("phase")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let output_tail = response
                .get("output_tail")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let spawn_count = response
                .get("spawn_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let seen_len = output_tail.len();
            let changed = match last_seen.get(session_id) {
                Some((last_phase, last_len, last_count)) => {
                    *last_phase != phase || *last_len != seen_len || *last_count != spawn_count
                }
                None => true,
            };
            if changed {
                let delta = match last_seen.get(session_id) {
                    Some((_, last_len, _)) if *last_len <= seen_len => {
                        output_tail[*last_len..].to_string()
                    }
                    _ => output_tail.clone(),
                };
                last_seen.insert(session_id.clone(), (phase.clone(), seen_len, spawn_count));
                let event = json!({
                    "execution_id": session_id,
                    "phase": phase,
                    "output_delta": delta,
                    "output_tail": output_tail,
                    "spawn_count": spawn_count,
                    "root_pid": response.get("root_pid"),
                });
                if socket
                    .send(Message::Text(event.to_string().into()))
                    .await
                    .is_err()
                {
                    return;
                }
            }
        }
        tokio::select! {
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Close(_))) | None => return,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => return,
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(200)) => {}
        }
    }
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
    // http-probe <port> <METHOD> <path> <body>
    let port: u16 = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(18080);
    let method = args.get(3).cloned().unwrap_or_else(|| "GET".to_string());
    let path = args.get(4).cloned().unwrap_or_else(|| "/healthz".to_string());
    let body = args.get(5).cloned().unwrap_or_default();
    let mut stream = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("http-probe connect: {err}");
            return 1;
        }
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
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

    let state = AppState {
        socket_path,
        counter: Arc::new(AtomicU64::new(1)),
        registry: Arc::new(Mutex::new(HashMap::new())),
    };
    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/executions", post(create_execution))
        .route("/executions/{id}", get(query_execution))
        .route("/executions/{id}/cancel", post(cancel_execution))
        .route("/executions/{id}/input", post(input_execution))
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
