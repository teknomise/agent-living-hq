//! agent-hq-executor (POC01.1): authenticated-IPC execution agent.
//!
//! Reuses the proven A09 Option B boundary (Unix domain socket,
//! length-prefixed JSON framing, SO_PEERCRED + uid + pid/starttime
//! pinned peer authentication re-read per connection, durable
//! idempotency ledger with DISPATCH_ATTEMPTED before spawn, never
//! exactly-once) and the A08 session-owned process-tree + PTY stack
//! (spawn_pty, census by SID, pidfd-verified cancellation). Option A
//! cgroup anchoring is NOT used (deferred to E02); recovery is
//! fail-closed UNKNOWN (Option B).
//!
//! Workloads are synthetic fixtures only (echo/hold/descendant/sleep
//! modes of the poc-fixture binary), spawned through a PTY as a
//! session-owned process tree.

use agent_hq_poc07::a09_procfs;
use agent_hq_poc07::cancellation::{cancel_tree, CancellationReport, TerminalStatus};
use agent_hq_poc07::framing::{read_frame, write_frame};
use agent_hq_poc07::identity;
use agent_hq_poc07::ledger::{ClaimOutcome, DispatchOutcome, Ledger, RecordState};
use agent_hq_poc07::events::{EventEnvelope, DURABLE, PTY};
use agent_hq_poc07::session::{DirectExit, OwnedSession};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{UnixListener, UnixStream};

#[derive(Debug, Clone)]
struct Config {
    socket_dir: PathBuf,
    socket_path: PathBuf,
    ledger_path: PathBuf,
    epoch_path: PathBuf,
    cp_identity_file: PathBuf,
    fixture_bin: PathBuf,
    ready_file: Option<PathBuf>,
    spawn_count_file: PathBuf,
    allow_unverified_cgroup: bool,
    // POC03 additions: native OpenCode integration.
    opencode_bin: PathBuf,
    opencode_model: Option<String>,
    workspace_root: PathBuf,
    // POC07 additions: per-session event spool.
    spool_dir: PathBuf,
    spool_retention_events: usize,
}

fn env_path(name: &str, fallback: PathBuf) -> PathBuf {
    std::env::var(name).map(PathBuf::from).unwrap_or(fallback)
}

fn parse_ms(name: &str, fallback: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(fallback)
}

impl Config {
    fn from_env() -> Self {
        let socket_dir = env_path(
            "POC01_SOCKET_DIR",
            PathBuf::from("/tmp/agent-hq-poc01-ipc"),
        );
        let socket_path = socket_dir.join("executor.sock");
        Config {
            socket_dir,
            socket_path,
            ledger_path: env_path(
                "POC01_LEDGER_PATH",
                PathBuf::from("/tmp/agent-hq-poc01-ledger.jsonl"),
            ),
            epoch_path: env_path(
                "POC01_EXTERNAL_EPOCH_PATH",
                PathBuf::from("/tmp/agent-hq-poc01-epoch.txt"),
            ),
            cp_identity_file: env_path(
                "POC01_CP_IDENTITY_FILE",
                PathBuf::from("/tmp/agent-hq-poc01-cp.identity"),
            ),
            fixture_bin: env_path(
                "POC01_FIXTURE_BIN",
                PathBuf::from("/workspace/target/debug/poc-fixture"),
            ),
            ready_file: std::env::var("POC01_READY_FILE").ok().map(PathBuf::from),
            spawn_count_file: env_path(
                "POC01_SPAWN_COUNT_FILE",
                PathBuf::from("/tmp/agent-hq-poc01-spawn-count.txt"),
            ),
            allow_unverified_cgroup: std::env::var("POC01_ALLOW_UNVERIFIED_CGROUP")
                .map(|v| v == "1")
                .unwrap_or(false),
            opencode_bin: env_path(
                "POC03_OPENCODE_BIN",
                PathBuf::from("/workspace/poc03run/bin/opencode"),
            ),
            opencode_model: std::env::var("POC03_MODEL")
                .ok()
                .filter(|v| !v.trim().is_empty()),
            workspace_root: env_path(
                "POC03_WORKSPACE_ROOT",
                PathBuf::from("/workspace/poc03run/workspaces"),
            ),
            spool_dir: env_path(
                "POC07_SPOOL_DIR",
                PathBuf::from("/tmp/agent-hq-poc07-spool"),
            ),
            spool_retention_events: parse_ms("POC07_SPOOL_RETENTION_EVENTS", 10000) as usize,
        }
    }
}

struct SessionEntry {
    ledger_key: String,
    principal: String,
    stream_id: String,
    is_opencode: bool,
    session: OwnedSession,
    terminal_recorded: bool,
    cached_phase: Option<String>,
    cached_exit: Option<DirectExit>,
    cached_report: Option<CancellationReport>,
    next_seq: u64,
    last_output_chars: usize,
}

fn spool_path_for(shared: &Shared, stream_id: &str) -> PathBuf {
    let sanitized: String = stream_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    shared.config.spool_dir.join(format!("{sanitized}.jsonl"))
}

impl SessionEntry {
    /// Append one envelope to this session's spool (POC07). Durable
    /// events are fsynced; PTY chunk events are flushed. Retention
    /// truncation keeps the newest `spool_retention_events` lines and
    /// never reuses sequence numbers.
    fn append_event(
        &mut self,
        shared: &Shared,
        event_type: &str,
        durability: &str,
        source_seq: Option<u64>,
        payload: Value,
    ) -> Result<EventEnvelope, String> {
        let seq = self.next_seq;
        let envelope = EventEnvelope::new(
            &self.stream_id,
            1,
            seq,
            source_seq,
            1,
            event_type,
            durability,
            payload,
        );
        envelope.validate()?;
        let path = spool_path_for(shared, &self.stream_id);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let line = serde_json::to_string(&envelope).map_err(|e| e.to_string())?;
        {
            use std::io::Write as _;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| e.to_string())?;
            writeln!(file, "{line}").map_err(|e| e.to_string())?;
            file.flush().map_err(|e| e.to_string())?;
            if durability == DURABLE {
                file.sync_all().map_err(|e| e.to_string())?;
            }
        }
        self.next_seq += 1;
        let retention = shared.config.spool_retention_events;
        if retention > 0 {
            if let Ok(text) = std::fs::read_to_string(&path) {
                let lines: Vec<&str> = text.lines().collect();
                if lines.len() > retention {
                    let keep = &lines[lines.len() - retention..];
                    let tmp = path.with_extension("jsonl.tmp");
                    if std::fs::write(&tmp, format!("{}\n", keep.join("\n"))).is_ok() {
                        let _ = std::fs::rename(&tmp, &path);
                    }
                }
            }
        }
        Ok(envelope)
    }

    fn capture_pty_chunk(&mut self, shared: &Shared) {
        let text = self.session.stdout_text();
        let total_chars = text.chars().count();
        if total_chars > self.last_output_chars {
            let chunk: String = text.chars().skip(self.last_output_chars).collect();
            let source_seq = self.last_output_chars as u64;
            self.last_output_chars = total_chars;
            let _ = self.append_event(shared, "pty.output", PTY, Some(source_seq), json!({"text": chunk}));
        }
    }
}

struct Shared {
    config: Config,
    ledger: std::sync::Mutex<Ledger>,
    sessions: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<SessionEntry>>>>,
    spawn_count: std::sync::Mutex<u64>,
}

impl Shared {
    fn spawn_count(&self) -> u64 {
        *self.spawn_count.lock().expect("spawn count mutex poisoned")
    }
    fn bump_spawn_count(&self) -> u64 {
        let mut guard = self.spawn_count.lock().expect("spawn count mutex poisoned");
        *guard += 1;
        let value = *guard;
        drop(guard);
        if let Some(parent) = self.config.spawn_count_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = self.config.spawn_count_file.with_extension("tmp");
        if std::fs::write(&tmp, format!("{value}\n")).is_ok() {
            let _ = std::fs::rename(&tmp, &self.config.spawn_count_file);
        }
        value
    }
    fn write_spawn_count_file(&self) {
        if let Some(parent) = self.config.spawn_count_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(
            &self.config.spawn_count_file,
            format!("{}\n", self.spawn_count()),
        );
    }
}

fn err_response(request_id: &str, code: &str, message: &str) -> Value {
    json!({
        "protocol_version": 1,
        "type": "Error",
        "request_id": request_id,
        "error_code": code,
        "error": message,
    })
}

fn tail_text(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else {
        text.chars().skip(count - max_chars).collect()
    }
}

struct Parsed {
    msg_type: String,
    request_id: String,
    idempotency_key: String,
    session_id: String,
    payload: Value,
}

fn req_str(obj: &Map<String, Value>, field: &str) -> Result<String, String> {
    obj.get(field)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("missing or empty field {field}"))
}

fn validate_message(value: &Value) -> Result<Parsed, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "message is not an object".to_string())?;
    let allowed_top = [
        "protocol_version",
        "type",
        "request_id",
        "idempotency_key",
        "session_id",
        "workspace_id",
        "execution_generation",
        "deadline_ms",
        "payload",
    ];
    for key in obj.keys() {
        if !allowed_top.contains(&key.as_str()) {
            return Err(format!("unknown top-level field {key}"));
        }
    }
    if obj.get("protocol_version").and_then(|v| v.as_u64()) != Some(1) {
        return Err("protocol_version must be 1".to_string());
    }
    let msg_type = req_str(obj, "type")?;
    match msg_type.as_str() {
        "SpawnRequest" | "CancelRequest" | "QueryState" | "InputRequest" | "Ping" | "EventFeed" => {}
        other => return Err(format!("unknown message type {other}")),
    }
    let request_id = req_str(obj, "request_id")?;
    let idempotency_key = obj
        .get("idempotency_key")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let session_id = obj
        .get("session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let payload = obj
        .get("payload")
        .cloned()
        .unwrap_or(Value::Object(Map::new()));
    let payload_obj = payload
        .as_object()
        .ok_or_else(|| "payload must be an object".to_string())?;
    let allowed_payload: &[&str] = match msg_type.as_str() {
        "SpawnRequest" => &[
            "fixture_mode",
            "prompt",
            "model",
            "native_session_id",
            "workdir",
        ],
        "CancelRequest" => &["grace_ms"],
        "QueryState" => &["idempotency_key"],
        "InputRequest" => &["data"],
        "EventFeed" => &["after_seq", "limit"],
        _ => &[],
    };
    for key in payload_obj.keys() {
        if !allowed_payload.contains(&key.as_str()) {
            return Err(format!("unknown payload field {key} for {msg_type}"));
        }
    }
    match msg_type.as_str() {
        "SpawnRequest" => {
            if idempotency_key.is_empty() {
                return Err("SpawnRequest requires idempotency_key".to_string());
            }
            if session_id.is_empty() {
                return Err("SpawnRequest requires session_id".to_string());
            }
            let mode = payload_obj
                .get("fixture_mode")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "SpawnRequest requires payload.fixture_mode".to_string())?;
            if !["echo", "hold", "descendant", "sleep", "ticker", "ticker-fast", "silent", "opencode"].contains(&mode) {
                return Err(format!("fixture_mode {mode} is not allowed"));
            }
            if mode == "opencode" {
                let prompt = payload_obj
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "opencode mode requires payload.prompt".to_string())?;
                if prompt.trim().is_empty() {
                    return Err("opencode prompt must be non-empty".to_string());
                }
                if let Some(nid) = payload_obj.get("native_session_id") {
                    if !nid.is_null() {
                        let nid = nid
                            .as_str()
                            .ok_or_else(|| "native_session_id must be a string".to_string())?;
                        if nid.is_empty()
                            || !nid
                                .chars()
                                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                        {
                            return Err("native_session_id has invalid characters".to_string());
                        }
                    }
                }
                if let Some(wd) = payload_obj.get("workdir").filter(|v| !v.is_null()) {
                    let wd = wd
                        .as_str()
                        .ok_or_else(|| "workdir must be a string".to_string())?;
                    let mut comps = std::path::Path::new(wd).components();
                    let valid = matches!(comps.next(), Some(std::path::Component::Normal(_)))
                        && comps.next().is_none();
                    if !valid {
                        return Err("workdir must be a single directory name".to_string());
                    }
                }
            }
        }
        "CancelRequest" | "InputRequest" | "EventFeed" => {
            if session_id.is_empty() {
                return Err(format!("{msg_type} requires session_id"));
            }
        }
        "QueryState" => {
            let key_ok = payload_obj
                .get("idempotency_key")
                .and_then(|v| v.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            if session_id.is_empty() && !key_ok {
                return Err("QueryState requires session_id or payload.idempotency_key".to_string());
            }
        }
        _ => {}
    }
    if msg_type == "InputRequest" {
        let _ = req_str(payload_obj, "data")
            .map_err(|_| "InputRequest requires payload.data (non-empty)".to_string())?;
    }
    Ok(Parsed {
        msg_type,
        request_id,
        idempotency_key,
        session_id,
        payload,
    })
}

fn record_terminal_quiet(shared: &Shared, principal: &str, key: &str, completed: bool, outcome: &str) {
    let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
    if let Err(err) = ledger.record_terminal(principal, key, completed, outcome) {
        eprintln!("[poc01-executor] record_terminal failed: {err}");
    }
}

/// POC03: extract the native OpenCode session id from JSON event
/// lines in captured output (keys `sessionID`/`sessionId`/`session_id`
/// or nested `session.id`). Returns the first observed id.
fn find_native_session_id(text: &str) -> Option<String> {
    fn search(value: &Value) -> Option<String> {
        match value {
            Value::Object(map) => {
                for key in ["sessionID", "sessionId", "session_id"] {
                    if let Some(v) = map.get(key).and_then(|v| v.as_str()) {
                        if !v.is_empty() {
                            return Some(v.to_string());
                        }
                    }
                }
                if let Some(inner) = map.get("session") {
                    if let Some(v) = inner.get("id").and_then(|v| v.as_str()) {
                        if !v.is_empty() {
                            return Some(v.to_string());
                        }
                    }
                }
                for v in map.values() {
                    if let Some(found) = search(v) {
                        return Some(found);
                    }
                }
                None
            }
            Value::Array(items) => {
                for item in items {
                    if let Some(found) = search(item) {
                        return Some(found);
                    }
                }
                None
            }
            _ => None,
        }
    }
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('{') {
            if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                if let Some(found) = search(&value) {
                    return Some(found);
                }
            }
        }
    }
    None
}

async fn handle_spawn_opencode(
    shared: &Arc<Shared>,
    principal: &str,
    parsed: &Parsed,
) -> Value {
    // Model selection: payload.model, else POC03_MODEL env, else None
    // meaning "OpenCode built-in default model" (no --model flag is
    // passed). Per administrator instruction 2026-12-15 the built-in
    // default is the authorized free route for this POC; when a model
    // is pinned it is recorded verbatim in the spawn response.
    let model: Option<String> = parsed
        .payload
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .or_else(|| shared.config.opencode_model.clone());
    let prompt = parsed
        .payload
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let native_session_id = parsed
        .payload
        .get("native_session_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let workdir_name = parsed
        .payload
        .get("workdir")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("workspace")
        .to_string();
    let workspace_path = shared.config.workspace_root.join(&workdir_name);
    if !workspace_path.is_dir() {
        return err_response(
            &parsed.request_id,
            "WORKSPACE_NOT_FOUND",
            &format!("workspace directory {} does not exist", workspace_path.display()),
        );
    }
    let workspace_str = match workspace_path.to_str() {
        Some(s) => s.to_string(),
        None => {
            return err_response(
                &parsed.request_id,
                "INVALID_REQUEST",
                "workspace path is not valid UTF-8",
            )
        }
    };

    let canonical = serde_json::to_string(&parsed.payload).unwrap_or_default();
    let hash = agent_hq_poc07::ledger::payload_hash(&canonical);
    let claim = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger.prepare(principal, &parsed.idempotency_key, &hash)
    };
    match claim {
        Ok(ClaimOutcome::New(_)) => {}
        Ok(ClaimOutcome::Existing(record)) => {
            return json!({
                "protocol_version": 1,
                "type": "SpawnResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "replayed": true,
                "idempotency_key": record.key,
                "session_id": record.session_id,
                "phase": record.state.as_str(),
                "pid": record.pid,
                "sid": record.sid,
                "opencode_session_id": native_session_id,
                "model": model,
                "spawn_count": shared.spawn_count(),
            });
        }
        Ok(ClaimOutcome::Conflict) => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "idempotency key already used with a different payload",
            );
        }
        Err(message) => {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    }
    let dispatched = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger.mark_dispatch_attempted(principal, &parsed.idempotency_key, None, None)
    };
    match dispatched {
        Ok(DispatchOutcome::Won(_)) => {}
        Ok(DispatchOutcome::Already(record)) => {
            return json!({
                "protocol_version": 1,
                "type": "SpawnResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "replayed": true,
                "idempotency_key": record.key,
                "session_id": record.session_id,
                "phase": record.state.as_str(),
                "pid": record.pid,
                "sid": record.sid,
                "opencode_session_id": native_session_id,
                "model": model,
                "spawn_count": shared.spawn_count(),
            });
        }
        Ok(DispatchOutcome::Conflict) => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "dispatch already attempted for this key with a different payload",
            );
        }
        Err(message) => {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    }

    let mut args: Vec<String> = vec![
        "run".to_string(),
        "--standalone".to_string(),
        "--format".to_string(),
        "json".to_string(),
        "--auto".to_string(),
    ];
    if let Some(m) = &model {
        args.push("--model".to_string());
        args.push(m.clone());
    }
    if let Some(nid) = &native_session_id {
        args.push("--session".to_string());
        args.push(nid.clone());
    }
    args.push(prompt.clone());
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let session = match OwnedSession::spawn_pty_cwd(
        shared.config.opencode_bin.as_os_str(),
        &arg_refs,
        24,
        120,
        &workspace_str,
    ) {
        Ok(session) => session,
        Err(err) => {
            record_terminal_quiet(
                shared,
                principal,
                &parsed.idempotency_key,
                false,
                &format!("opencode_spawn_failed:{err}"),
            );
            return err_response(
                &parsed.request_id,
                "SPAWN_FAILED",
                &format!("opencode spawn failed: {err}"),
            );
        }
    };
    let (pid, starttime, sid, pgid) = (
        session.root_pid,
        session.root_starttime,
        session.sid,
        session.pgid,
    );
    {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        if let Err(message) = ledger.record_executing(
            principal,
            &parsed.idempotency_key,
            &parsed.session_id,
            1,
            pid,
            starttime,
            sid,
            pgid,
            None,
            None,
        ) {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    }
    let spawn_count = shared.bump_spawn_count();
    eprintln!(
        "[poc03-executor] spawned opencode session={} pid={pid} sid={sid} model={model:?} native={:?} spawn_count={spawn_count}",
        parsed.session_id, native_session_id
    );
    let entry = Arc::new(tokio::sync::Mutex::new(SessionEntry {
        ledger_key: parsed.idempotency_key.clone(),
        principal: principal.to_string(),
        stream_id: parsed.session_id.clone(),
        is_opencode: true,
        session,
        terminal_recorded: false,
        cached_phase: None,
        cached_exit: None,
        cached_report: None,
        next_seq: 1,
        last_output_chars: 0,
    }));
    let entry_for_event = Arc::clone(&entry);
    shared
        .sessions
        .lock()
        .expect("sessions mutex poisoned")
        .insert(parsed.session_id.clone(), entry);
    {
        let mut e = entry_for_event.lock().await;
        let _ = e.append_event(
            shared,
            "execution.executing",
            DURABLE,
            None,
            json!({"root_pid": pid, "sid": sid, "pgid": pgid, "mode": "opencode", "model": model}),
        );
    }
    spawn_poller(Arc::clone(shared), parsed.session_id.clone());
    json!({
        "protocol_version": 1,
        "type": "SpawnResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "replayed": false,
        "idempotency_key": parsed.idempotency_key,
        "session_id": parsed.session_id,
        "phase": "EXECUTING",
        "pid": pid,
        "sid": sid,
        "pgid": pgid,
        "starttime": starttime,
        "opencode_session_id": native_session_id,
        "model": model,
        "spawn_count": spawn_count,
    })
}

async fn handle_spawn(
    shared: &Arc<Shared>,
    principal: &str,
    parsed: &Parsed,
) -> Value {
    let mode = parsed
        .payload
        .get("fixture_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if mode == "opencode" {
        return handle_spawn_opencode(shared, principal, parsed).await;
    }
    let canonical = serde_json::to_string(&parsed.payload).unwrap_or_default();
    let hash = agent_hq_poc07::ledger::payload_hash(&canonical);

    // Durable claim first (A09 Option B): PREPARED is fsynced before any
    // dispatch decision; DISPATCH_ATTEMPTED is fsynced before spawn.
    let claim = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger.prepare(principal, &parsed.idempotency_key, &hash)
    };
    let record = match claim {
        Ok(ClaimOutcome::New(record)) => record,
        Ok(ClaimOutcome::Existing(record)) => {
            return json!({
                "protocol_version": 1,
                "type": "SpawnResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "replayed": true,
                "idempotency_key": record.key,
                "session_id": record.session_id,
                "phase": record.state.as_str(),
                "pid": record.pid,
                "sid": record.sid,
                "spawn_count": shared.spawn_count(),
            });
        }
        Ok(ClaimOutcome::Conflict) => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "idempotency key already used with a different payload",
            );
        }
        Err(message) => {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    };
    let dispatched = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger.mark_dispatch_attempted(principal, &parsed.idempotency_key, None, None)
    };
    match dispatched {
        Ok(DispatchOutcome::Won(_)) => {}
        Ok(DispatchOutcome::Already(record)) => {
            return json!({
                "protocol_version": 1,
                "type": "SpawnResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "replayed": true,
                "idempotency_key": record.key,
                "session_id": record.session_id,
                "phase": record.state.as_str(),
                "pid": record.pid,
                "sid": record.sid,
                "spawn_count": shared.spawn_count(),
            });
        }
        Ok(DispatchOutcome::Conflict) => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "dispatch already attempted for this key with a different payload",
            );
        }
        Err(message) => {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    }

    // Spawn only after DISPATCH_ATTEMPTED is durable (at-most-once).
    // Silent mode additionally receives a ready-file path (argv[2])
    // the fixture creates after disabling PTY echo (T16 barrier).
    let ready_path = spool_path_for(shared, &parsed.session_id).with_extension("jsonl.ready");
    let fixture_args: Vec<String> = if mode == "silent" {
        vec![mode.clone(), ready_path.to_string_lossy().into_owned()]
    } else {
        vec![mode.clone()]
    };
    let fixture_arg_refs: Vec<&str> = fixture_args.iter().map(|s| s.as_str()).collect();
    let session = match OwnedSession::spawn_pty(
        shared.config.fixture_bin.as_os_str(),
        &fixture_arg_refs,
        24,
        80,
    ) {
        Ok(session) => session,
        Err(err) => {
            record_terminal_quiet(
                shared,
                principal,
                &parsed.idempotency_key,
                false,
                &format!("spawn_failed:{err}"),
            );
            return err_response(
                &parsed.request_id,
                "SPAWN_FAILED",
                &format!("pty spawn failed: {err}"),
            );
        }
    };
    let (pid, starttime, sid, pgid) = (
        session.root_pid,
        session.root_starttime,
        session.sid,
        session.pgid,
    );
    {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        if let Err(message) = ledger.record_executing(
            principal,
            &parsed.idempotency_key,
            &parsed.session_id,
            1,
            pid,
            starttime,
            sid,
            pgid,
            None,
            None,
        ) {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    }
    let spawn_count = shared.bump_spawn_count();
    eprintln!(
        "[poc01-executor] spawned session={} pid={pid} sid={sid} spawn_count={spawn_count}",
        parsed.session_id
    );
    let entry = Arc::new(tokio::sync::Mutex::new(SessionEntry {
        ledger_key: parsed.idempotency_key.clone(),
        principal: principal.to_string(),
        stream_id: parsed.session_id.clone(),
        is_opencode: false,
        session,
        terminal_recorded: false,
        cached_phase: None,
        cached_exit: None,
        cached_report: None,
        next_seq: 1,
        last_output_chars: 0,
    }));
    let entry_for_event = Arc::clone(&entry);
    shared
        .sessions
        .lock()
        .expect("sessions mutex poisoned")
        .insert(parsed.session_id.clone(), entry);
    {
        let mut e = entry_for_event.lock().await;
        let _ = e.append_event(
            shared,
            "execution.executing",
            DURABLE,
            None,
            json!({"root_pid": pid, "sid": sid, "pgid": pgid, "mode": mode.as_str()}),
        );
    }
    spawn_poller(Arc::clone(shared), parsed.session_id.clone());
    let _ = record;
    json!({
        "protocol_version": 1,
        "type": "SpawnResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "replayed": false,
        "idempotency_key": parsed.idempotency_key,
        "session_id": parsed.session_id,
        "phase": "EXECUTING",
        "pid": pid,
        "sid": sid,
        "pgid": pgid,
        "starttime": starttime,
        "spawn_count": spawn_count,
    })
}

/// POC07: per-session spool poller. Lives in the Executor, so PTY
/// chunks and terminal transitions keep spooling while the CP is
/// down (T06). Exactly one terminal durable event is appended: the
/// first of poller/query/cancel to observe the exit records it.
fn spawn_poller(shared: Arc<Shared>, session_id: String) {
    tokio::spawn(async move {
        loop {
            let Some(entry_arc) = get_entry(&shared, &session_id) else {
                return;
            };
            let terminal_done = {
                let mut entry = entry_arc.lock().await;
                entry.session.drain_pty();
                entry.capture_pty_chunk(&shared);
                match entry.session.try_wait_direct() {
                    Ok(Some(exit)) => {
                        if !entry.terminal_recorded {
                            let _ = entry.session.finish_io().await;
                            entry.session.drain_pty();
                            entry.capture_pty_chunk(&shared);
                            let outcome = format!(
                                "exit success={} code={:?} signal={:?}",
                                exit.success, exit.code, exit.signal
                            );
                            record_terminal_quiet(
                                &shared,
                                &entry.principal.clone(),
                                &entry.ledger_key.clone(),
                                exit.success,
                                &outcome,
                            );
                            let event_type = if exit.success {
                                "execution.completed"
                            } else {
                                "execution.failed"
                            };
                            let root_pid = entry.session.root_pid;
                            let _ = entry.append_event(
                                &shared,
                                event_type,
                                DURABLE,
                                None,
                                json!({"exit": exit_json(&exit), "root_pid": root_pid}),
                            );
                            entry.terminal_recorded = true;
                            entry.cached_phase = Some(
                                if exit.success { "COMPLETED" } else { "FAILED" }.to_string(),
                            );
                            entry.cached_exit = Some(exit.clone());
                        }
                        entry.terminal_recorded
                    }
                    _ => entry.terminal_recorded,
                }
            };
            if terminal_done {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
}

fn get_entry(shared: &Shared, session_id: &str) -> Option<Arc<tokio::sync::Mutex<SessionEntry>>> {
    shared
        .sessions
        .lock()
        .expect("sessions mutex poisoned")
        .get(session_id)
        .cloned()
}

fn exit_json(exit: &DirectExit) -> Value {
    json!({
        "success": exit.success,
        "code": exit.code,
        "signal": exit.signal,
    })
}

fn report_json(report: &CancellationReport) -> Value {
    json!({
        "status": format!("{:?}", report.status),
        "direct_child_reaped": report.direct_child_reaped,
        "session_empty": report.session_empty,
        "io_end_observed": report.io_end_observed,
        "io_workers_joined": report.io_workers_joined,
        "escaped": report.escaped,
        "zombies": report.zombies,
        "elapsed_ms": report.elapsed.as_millis() as u64,
        "failure_detail": report.failure_detail,
    })
}

async fn handle_query(
    shared: &Arc<Shared>,
    principal: &str,
    parsed: &Parsed,
) -> Value {
    if let Some(entry_arc) = get_entry(shared, &parsed.session_id) {
        let mut entry = entry_arc.lock().await;
        entry.session.drain_pty();
        // R1 consistency: spool any newly drained PTY chunk BEFORE
        // capturing head_seq/output_tail, so the snapshot tail can
        // never contain text whose spool event is still unappended
        // (which the poller would then deliver again as live).
        entry.capture_pty_chunk(shared);
        let native_session_id = find_native_session_id(&entry.session.stdout_text());
        // R1: head_seq is captured under the same entry lock as the
        // snapshot state below, so (phase, output_tail, head_seq) are
        // a consistent as-of-head snapshot.
        let mut head_seq = entry.next_seq.saturating_sub(1);
        if let Some(report) = entry.cached_report.clone() {
            return json!({
                "protocol_version": 1,
                "type": "QueryResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "session_id": parsed.session_id,
                "phase": entry.cached_phase.clone().unwrap_or_else(|| "TERMINATED".to_string()),
                "opencode_session_id": native_session_id,
                "head_seq": head_seq,
                "root_pid": entry.session.root_pid,
                "sid": entry.session.sid,
                "output_tail": tail_text(&entry.session.stdout_text(), 16384),
                "spawn_count": shared.spawn_count(),
                "report": report_json(&report),
                "direct_exit": entry.cached_exit.as_ref().map(exit_json),
            });
        }
        match entry.session.try_wait_direct() {
            Ok(Some(exit)) => {
                if !entry.terminal_recorded {
                    let _ = entry.session.finish_io().await;
                    entry.session.drain_pty();
                    let outcome = format!(
                        "exit success={} code={:?} signal={:?}",
                        exit.success, exit.code, exit.signal
                    );
                    record_terminal_quiet(
                        shared,
                        principal,
                        &entry.ledger_key.clone(),
                        exit.success,
                        &outcome,
                    );
                    entry.capture_pty_chunk(shared);
                    let root_pid = entry.session.root_pid;
                    let _ = entry.append_event(
                        shared,
                        if exit.success {
                            "execution.completed"
                        } else {
                            "execution.failed"
                        },
                        DURABLE,
                        None,
                        json!({"exit": exit_json(&exit), "root_pid": root_pid}),
                    );
                    entry.terminal_recorded = true;
                    // R1: head must include the terminal event just appended.
                    head_seq = entry.next_seq.saturating_sub(1);
                    entry.cached_phase = Some(
                        if exit.success { "COMPLETED" } else { "FAILED" }.to_string(),
                    );
                    entry.cached_exit = Some(exit.clone());
                }
                let phase = entry
                    .cached_phase
                    .clone()
                    .unwrap_or_else(|| "TERMINATED".to_string());
                json!({
                    "protocol_version": 1,
                    "type": "QueryResponse",
                    "request_id": parsed.request_id,
                    "ok": true,
                    "session_id": parsed.session_id,
                    "phase": phase,
                    "opencode_session_id": native_session_id,
                    "head_seq": head_seq,
                    "root_pid": entry.session.root_pid,
                    "sid": entry.session.sid,
                    "output_tail": tail_text(&entry.session.stdout_text(), 16384),
                    "spawn_count": shared.spawn_count(),
                    "direct_reaped": entry.cached_exit.is_some(),
                    "direct_exit": entry.cached_exit.as_ref().map(exit_json),
                })
            }
            Ok(None) => {
                let census_pids: Vec<u32> = entry
                    .session
                    .census()
                    .map(|members| members.iter().map(|m| m.pid).collect())
                    .unwrap_or_default();
                json!({
                    "protocol_version": 1,
                    "type": "QueryResponse",
                    "request_id": parsed.request_id,
                    "ok": true,
                    "session_id": parsed.session_id,
                    "phase": "RUNNING",
                    "opencode_session_id": native_session_id,
                    "head_seq": head_seq,
                    "root_pid": entry.session.root_pid,
                    "sid": entry.session.sid,
                    "pgid": entry.session.pgid,
                    "output_tail": tail_text(&entry.session.stdout_text(), 16384),
                    "spawn_count": shared.spawn_count(),
                    "census_pids": census_pids,
                    "direct_reaped": false,
                })
            }
            Err(err) => err_response(
                &parsed.request_id,
                "QUERY_FAILED",
                &format!("try_wait failed: {err}"),
            ),
        }
    } else {
        // Ledger-only recovery (Option B, fail-closed): never respawn.
        let key = parsed
            .payload
            .get("idempotency_key")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| {
                shared
                    .ledger
                    .lock()
                    .expect("ledger mutex poisoned")
                    .records()
                    .into_iter()
                    .find(|r| r.session_id.as_deref() == Some(parsed.session_id.as_str()))
                    .map(|r| r.key)
            });
        let Some(key) = key else {
            return err_response(
                &parsed.request_id,
                "NOT_FOUND",
                "unknown session_id and no ledger record",
            );
        };
        let record = {
            let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
            ledger.get(principal, &key)
        };
        let Some(record) = record else {
            return err_response(&parsed.request_id, "NOT_FOUND", "no ledger record for key");
        };
        let (phase, reconciled) = match record.state {
            RecordState::Executing => {
                let alive = match (record.pid, record.starttime, record.sid) {
                    (Some(pid), Some(starttime), Some(sid)) => {
                        match a09_procfs::read_stat_optional(pid) {
                            Ok(Some(info)) => {
                                info.starttime == starttime && info.session == sid && info.is_active()
                            }
                            _ => false,
                        }
                    }
                    _ => false,
                };
                if alive {
                    ("RECONCILED_RUNNING".to_string(), true)
                } else {
                    ("UNKNOWN".to_string(), false)
                }
            }
            RecordState::Completed => (record.state.as_str().to_string(), false),
            RecordState::Unknown | RecordState::Tombstone | RecordState::Purged => {
                ("UNKNOWN".to_string(), false)
            }
            _ => ("UNKNOWN".to_string(), false),
        };
        let head_seq = spool_head_seq(shared, &parsed.session_id);
        json!({
            "protocol_version": 1,
            "type": "QueryResponse",
            "request_id": parsed.request_id,
            "ok": true,
            "session_id": record.session_id,
            "idempotency_key": record.key,
            "ledger_phase": record.state.as_str(),
            "phase": phase,
            "reconciled": reconciled,
            "pid": record.pid,
            "sid": record.sid,
            "pgid": record.pgid,
            "outcome": record.outcome,
            "head_seq": head_seq,
            "spawn_count": shared.spawn_count(),
        })
    }
}

async fn handle_cancel(
    shared: &Arc<Shared>,
    principal: &str,
    parsed: &Parsed,
) -> Value {
    let Some(entry_arc) = get_entry(shared, &parsed.session_id) else {
        return err_response(
            &parsed.request_id,
            "NOT_FOUND",
            "unknown session_id (no live session entry; nothing cancelled)",
        );
    };
    let grace_ms = parsed
        .payload
        .get("grace_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(2000)
        .min(10_000);
    let mut entry = entry_arc.lock().await;
    entry.session.drain_pty();
    let report = cancel_tree(&mut entry.session, Duration::from_millis(grace_ms)).await;
    entry.session.drain_pty();
    if !entry.terminal_recorded {
        record_terminal_quiet(
            shared,
            principal,
            &entry.ledger_key.clone(),
            false,
            &format!("cancelled:{:?}", report.status),
        );
        entry.capture_pty_chunk(shared);
        let root_pid = entry.session.root_pid;
        let _ = entry.append_event(
            shared,
            "execution.cancelled",
            DURABLE,
            None,
            json!({"report": report_json(&report), "root_pid": root_pid}),
        );
        entry.terminal_recorded = true;
    }
    entry.cached_phase = Some(
        if report.status == TerminalStatus::VerifiedCleanWithinSession {
            "CANCELLED".to_string()
        } else {
            format!("{:?}", report.status)
        },
    );
    entry.cached_exit = report.direct_exit.clone();
    entry.cached_report = Some(report.clone());
    json!({
        "protocol_version": 1,
        "type": "QueryResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "session_id": parsed.session_id,
        "phase": entry.cached_phase.clone().unwrap_or_default(),
        "root_pid": entry.session.root_pid,
        "sid": entry.session.sid,
        "output_tail": tail_text(&entry.session.stdout_text(), 16384),
        "spawn_count": shared.spawn_count(),
        "report": report_json(&report),
        "direct_exit": entry.cached_exit.as_ref().map(exit_json),
    })
}

async fn handle_input(shared: &Arc<Shared>, parsed: &Parsed) -> Value {
    let Some(entry_arc) = get_entry(shared, &parsed.session_id) else {
        return err_response(
            &parsed.request_id,
            "NOT_FOUND",
            "unknown session_id",
        );
    };
    let data = parsed
        .payload
        .get("data")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let entry = entry_arc.lock().await;
    if entry.is_opencode {
        return err_response(
            &parsed.request_id,
            "INPUT_UNSUPPORTED",
            "opencode run sessions take their prompt at spawn; resume via a new SpawnRequest with native_session_id",
        );
    }
    match entry
        .session
        .pty_write_bounded(data.as_bytes(), Duration::from_secs(5))
    {
        Ok(()) => json!({
            "protocol_version": 1,
            "type": "InputResponse",
            "request_id": parsed.request_id,
            "ok": true,
            "session_id": parsed.session_id,
            "written": data.len(),
        }),
        Err(message) => err_response(&parsed.request_id, "INPUT_FAILED", &message),
    }
}

fn spool_head_seq(shared: &Shared, stream_id: &str) -> u64 {
    let path = spool_path_for(shared, stream_id);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return 0;
    };
    let mut head = 0u64;
    for line in text.lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line.trim()) {
            if let Some(seq) = value.get("stream_seq").and_then(|v| v.as_u64()) {
                if seq > head {
                    head = seq;
                }
            }
        }
    }
    head
}

/// POC07: serve spool events after a cursor. Works even when the
/// live session entry is gone (executor restart), as long as the
/// spool file persists — the file is the feed's durable source.
fn handle_event_feed(shared: &Arc<Shared>, parsed: &Parsed) -> Value {
    let after_seq = parsed
        .payload
        .get("after_seq")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let limit = parsed
        .payload
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(200)
        .min(1000);
    let path = spool_path_for(shared, &parsed.session_id);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => {
            return err_response(
                &parsed.request_id,
                "NOT_FOUND",
                "no event spool for session_id",
            )
        }
    };
    let mut events: Vec<Value> = Vec::new();
    let mut head_seq: u64 = 0;
    let mut oldest_seq: u64 = 0;
    for (index, line) in text.lines().enumerate() {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let seq = value.get("stream_seq").and_then(|v| v.as_u64()).unwrap_or(0);
        if index == 0 {
            oldest_seq = seq;
        }
        if seq > head_seq {
            head_seq = seq;
        }
        if seq > after_seq && (events.len() as u64) < limit {
            events.push(value);
        }
    }
    json!({
        "protocol_version": 1,
        "type": "EventFeedResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "session_id": parsed.session_id,
        "generation": 1,
        "head_seq": head_seq,
        "oldest_seq": oldest_seq,
        "events": events,
        "spawn_count": shared.spawn_count(),
    })
}

async fn handle_conn(mut stream: UnixStream, shared: Arc<Shared>) {
    let peer = match identity::verify_peer(
        &stream,
        &shared.config.cp_identity_file,
        shared.config.allow_unverified_cgroup,
    ) {
        Ok(peer) => peer,
        Err(err) => {
            eprintln!("[poc01-executor] peer rejected: {err}");
            return;
        }
    };
    loop {
        let frame = match read_frame(&mut stream).await {
            Ok(Some(value)) => value,
            Ok(None) => return,
            Err(err) => {
                eprintln!("[poc01-executor] read_frame ended: {err}");
                return;
            }
        };
        let parsed = match validate_message(&frame) {
            Ok(parsed) => parsed,
            Err(message) => {
                let request_id = frame
                    .get("request_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let _ = write_frame(
                    &mut stream,
                    &err_response(&request_id, "INVALID_REQUEST", &message),
                )
                .await;
                continue;
            }
        };
        let response = match parsed.msg_type.as_str() {
            "SpawnRequest" => handle_spawn(&shared, &peer.principal, &parsed).await,
            "CancelRequest" => handle_cancel(&shared, &peer.principal, &parsed).await,
            "QueryState" => handle_query(&shared, &peer.principal, &parsed).await,
            "InputRequest" => handle_input(&shared, &parsed).await,
            "EventFeed" => handle_event_feed(&shared, &parsed),
            "Ping" => json!({
                "protocol_version": 1,
                "type": "PingResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "pong": true,
                "principal": peer.principal,
                "spawn_count": shared.spawn_count(),
                "ledger_epoch": shared.ledger.lock().expect("ledger mutex poisoned").epoch(),
            }),
            _ => err_response(&parsed.request_id, "INVALID_REQUEST", "unhandled type"),
        };
        if write_frame(&mut stream, &response).await.is_err() {
            return;
        }
    }
}

fn provision_socket(config: &Config) -> std::io::Result<UnixListener> {
    std::fs::create_dir_all(&config.socket_dir)?;
    {
        let mut perms = std::fs::metadata(&config.socket_dir)?.permissions();
        perms.set_mode(0o710);
        std::fs::set_permissions(&config.socket_dir, perms)?;
    }
    match std::fs::symlink_metadata(&config.socket_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "socket path is a symlink; refusing to bind",
                ));
            }
            if meta.file_type().is_socket() {
                std::fs::remove_file(&config.socket_path)?;
            } else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "socket path exists and is not a socket; refusing to bind",
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let listener = UnixListener::bind(&config.socket_path)?;
    {
        let mut perms = std::fs::metadata(&config.socket_path)?.permissions();
        perms.set_mode(0o660);
        std::fs::set_permissions(&config.socket_path, perms)?;
    }
    let meta = std::fs::metadata(&config.socket_path)?;
    if !meta.file_type().is_socket() || meta.permissions().mode() & 0o777 != 0o660 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "socket post-bind verification failed",
        ));
    }
    Ok(listener)
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env();
    let retention_ms = parse_ms("POC01_RETENTION_MS", 86_400_000);
    let tombstone_ms = parse_ms("POC01_TOMBSTONE_MS", 604_800_000);
    let ledger = Ledger::open(
        &config.ledger_path,
        &config.epoch_path,
        retention_ms,
        tombstone_ms,
    )
    .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
    ledger
        .verify_lock_ancestry()
        .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
    let initial_count: u64 = std::fs::read_to_string(&config.spawn_count_file)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    let shared = Arc::new(Shared {
        config: config.clone(),
        ledger: std::sync::Mutex::new(ledger),
        sessions: std::sync::Mutex::new(HashMap::new()),
        spawn_count: std::sync::Mutex::new(initial_count),
    });
    shared.write_spawn_count_file();
    let listener = provision_socket(&config)?;
    if let Some(ready) = &config.ready_file {
        if let Some(parent) = ready.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(
            ready,
            format!(
                "ready socket={} pid={}\n",
                config.socket_path.display(),
                std::process::id()
            ),
        );
    }
    eprintln!(
        "[poc01-executor] listening socket={} ledger_epoch={}",
        config.socket_path.display(),
        shared.ledger.lock().expect("ledger mutex poisoned").epoch()
    );
    loop {
        match listener.accept().await {
            Ok((stream, _addr)) => {
                let handler_shared = Arc::clone(&shared);
                tokio::spawn(async move {
                    handle_conn(stream, handler_shared).await;
                });
            }
            Err(err) => {
                eprintln!("[poc01-executor] accept error: {err}");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}
