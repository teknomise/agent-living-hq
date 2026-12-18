use agent_hq_a09_poc::framing::write_frame;
use agent_hq_a09_poc::identity::{verify_peer, PeerIdentity};
use agent_hq_a09_poc::ledger::{
    now_ms, payload_hash, ClaimOutcome, DispatchOutcome, Ledger, LedgerRecord, RecordState,
};
use agent_hq_a09_poc::pidfd::{self, SignalError};
use agent_hq_a09_poc::procfs::{self, ProcInfo};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

#[derive(Clone)]
struct Config {
    socket_dir: PathBuf,
    socket_path: PathBuf,
    ledger_path: PathBuf,
    epoch_path: PathBuf,
    identity_path: PathBuf,
    allowed_workspaces: Vec<String>,
    fixture_bin: PathBuf,
    launcher_bin: PathBuf,
    cgroup_root: Option<PathBuf>,
    cgroup_gate: agent_hq_a09_poc::cgroup::CgroupGate,
    workload_uid: Option<u32>,
    allow_unverified_cgroup: bool,
    crash_point: String,
    ready_file: Option<PathBuf>,
    retention_ms: u64,
    tombstone_ms: u64,
    io_timeout_ms: u64,
}

impl Config {
    fn from_env() -> Self {
        let socket_dir = PathBuf::from(
            std::env::var("A09_SOCKET_DIR").unwrap_or_else(|_| "/tmp/agent-hq-a09-ipc".to_string()),
        );
        let current_exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let parse_ms = |name: &str, default: u64| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(default)
        };
        let cgroup_root = std::env::var("A09_CGROUP_ROOT")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let workload_uid = std::env::var("A09_WORKLOAD_UID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok());
        let cgroup_gate =
            agent_hq_a09_poc::cgroup::evaluate_gate(cgroup_root.as_deref(), workload_uid);
        Self {
            socket_path: socket_dir.join("executor.sock"),
            socket_dir,
            ledger_path: PathBuf::from(
                std::env::var("A09_LEDGER_PATH").unwrap_or_else(|_| "/tmp/agent-hq-a09-ledger.jsonl".to_string()),
            ),
            epoch_path: PathBuf::from(
                std::env::var("A09_EXTERNAL_EPOCH_PATH").unwrap_or_else(|_| "/tmp/agent-hq-a09-epoch.txt".to_string()),
            ),
            identity_path: PathBuf::from(
                std::env::var("A09_CP_IDENTITY_FILE").unwrap_or_else(|_| "/tmp/agent-hq-a09-cp.identity".to_string()),
            ),
            allowed_workspaces: std::env::var("A09_ALLOWED_WORKSPACES")
                .unwrap_or_else(|_| "ws-test".to_string())
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            fixture_bin: PathBuf::from(
                std::env::var("A09_FIXTURE_BIN")
                    .unwrap_or_else(|_| current_exe_dir.join("fixture").to_string_lossy().into_owned()),
            ),
            launcher_bin: PathBuf::from(
                std::env::var("A09_LAUNCHER_BIN")
                    .unwrap_or_else(|_| current_exe_dir.join("launcher").to_string_lossy().into_owned()),
            ),
            cgroup_root,
            cgroup_gate,
            workload_uid,
            allow_unverified_cgroup: std::env::var("A09_ALLOW_UNVERIFIED_CGROUP").map(|v| v == "1").unwrap_or(false),
            crash_point: std::env::var("A09_CRASH_POINT").unwrap_or_default(),
            ready_file: std::env::var("A09_READY_FILE").ok().map(PathBuf::from),
            retention_ms: parse_ms("A09_RETENTION_MS", 86_400_000),
            tombstone_ms: parse_ms("A09_TOMBSTONE_MS", 604_800_000),
            io_timeout_ms: parse_ms("A09_IO_TIMEOUT_MS", 10_000),
        }
    }
}

struct SessionEntry {
    child: Child,
    root_pid: u32,
    sid: i32,
    starttime: u64,
    generation: u64,
    ledger_principal: String,
    ledger_key: String,
    known: Vec<(u32, u64)>,
    stdout_task: Option<JoinHandle<io::Result<Vec<u8>>>>,
    stderr_task: Option<JoinHandle<io::Result<Vec<u8>>>>,
    stdout_data: Option<Vec<u8>>,
    stderr_data: Option<Vec<u8>>,
    direct_exit: Option<Value>,
    last_report: Option<Value>,
}

struct Shared {
    config: Config,
    ledger: std::sync::Mutex<Ledger>,
    sessions: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<SessionEntry>>>>,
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

fn maybe_crash(config: &Config, point: &str) {
    if config.crash_point == point {
        eprintln!("[a09-executor] simulated crash at {point}");
        std::process::exit(101);
    }
}

fn canonical_payload(payload: &Value) -> String {
    serde_json::to_string(payload).unwrap_or_default()
}

fn record_response(record: &LedgerRecord, extra: Value) -> Value {
    let mut base = json!({
        "protocol_version": 1,
        "type": "Ack",
        "request_id": extra.get("request_id").cloned().unwrap_or(Value::Null),
        "idempotency_key": record.key,
        "session_id": record.session_id,
        "execution_generation": record.generation,
        "phase": record.state.as_str(),
        "pid": record.pid,
        "sid": record.sid,
        "pgid": record.pgid,
        "anchor": record.anchor,
        "anchor_id": record.anchor_id,
        "outcome": record.outcome,
    });
    if let Some(obj) = extra.as_object() {
        for (key, value) in obj {
            base.as_object_mut()
                .expect("base is object")
                .insert(key.clone(), value.clone());
        }
    }
    base
}

async fn entry_try_wait(entry: &mut SessionEntry) -> io::Result<Option<Value>> {
    use std::os::unix::process::ExitStatusExt;
    match entry.child.try_wait()? {
        Some(status) => {
            let value = json!({
                "success": status.success(),
                "code": status.code(),
                "signal": status.signal().map(|s| signal_name(s)),
            });
            if entry.direct_exit.is_none() {
                entry.direct_exit = Some(value.clone());
            }
            Ok(Some(value))
        }
        None => Ok(entry.direct_exit.clone()),
    }
}

fn signal_name(signal: i32) -> String {
    match signal {
        1 => "SIGHUP".to_string(),
        2 => "SIGINT".to_string(),
        9 => "SIGKILL".to_string(),
        15 => "SIGTERM".to_string(),
        other => format!("SIG{other}"),
    }
}

async fn entry_finish_io(entry: &mut SessionEntry, timeout: Duration) -> (bool, bool) {
    if entry.stdout_data.is_some() && entry.stderr_data.is_some() {
        return (true, true);
    }
    let mut out_task = entry.stdout_task.take();
    let mut err_task = entry.stderr_task.take();
    let joined = match (out_task.as_mut(), err_task.as_mut()) {
        (Some(out), Some(err)) => {
            match tokio::time::timeout(timeout, async { tokio::join!(&mut *out, &mut *err) }).await {
                Ok((out_res, err_res)) => {
                    if let Ok(Ok(bytes)) = out_res {
                        entry.stdout_data = Some(bytes);
                    }
                    if let Ok(Ok(bytes)) = err_res {
                        entry.stderr_data = Some(bytes);
                    }
                    true
                }
                Err(_) => false,
            }
        }
        _ => true,
    };
    if !joined {
        entry.stdout_task = out_task;
        entry.stderr_task = err_task;
        return (false, false);
    }
    let eof = entry.stdout_data.is_some() && entry.stderr_data.is_some();
    (eof, true)
}

async fn entry_stop_io(entry: &mut SessionEntry) -> (bool, bool) {
    if let Some(mut task) = entry.stdout_task.take() {
        task.abort();
        let _ = (&mut task).await;
    }
    if let Some(mut task) = entry.stderr_task.take() {
        task.abort();
        let _ = (&mut task).await;
    }
    let eof = entry.stdout_data.is_some() && entry.stderr_data.is_some();
    (eof, true)
}

fn entry_stdout(entry: &SessionEntry) -> String {
    entry
        .stdout_data
        .as_ref()
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default()
}

fn escaped_pids(entry: &SessionEntry, sid: i32) -> Vec<u32> {
    let mut escaped = Vec::new();
    for (pid, starttime) in &entry.known {
        if let Ok(Some(info)) = procfs::read_stat_optional(*pid) {
            if info.starttime == *starttime && info.session != sid {
                escaped.push(*pid);
            }
        }
    }
    escaped
}

fn signal_members(
    sid: i32,
    signal: i32,
    signalled: &mut HashSet<u32>,
) -> Result<Vec<ProcInfo>, String> {
    let members = procfs::census_by_sid(sid).map_err(|err| format!("census: {err}"))?;
    for member in members.iter().filter(|m| m.is_active()) {
        if signalled.insert(member.pid) {
            match pidfd::signal_verified(member, signal) {
                Ok(()) | Err(SignalError::AlreadyGone) => {}
                Err(SignalError::IdentityMismatch { .. }) => {
                    signalled.remove(&member.pid);
                }
                Err(err) => return Err(format!("signal pid {}: {err}", member.pid)),
            }
        }
    }
    Ok(members)
}

fn create_anchor(
    config: &Config,
    principal: &str,
    key: &str,
) -> Option<(String, String)> {
    // Capability-gated: returns None (Option B) unless the full gate in
    // cgroup::evaluate_gate passed at startup AND this per-execution
    // creation verifies. Mere existence of a cgroup-looking path is
    // never sufficient.
    agent_hq_a09_poc::cgroup::create_anchor(
        &config.cgroup_gate,
        principal,
        key,
        &payload_hash(&format!("{principal}:{key}")),
    )
}

fn correlate_anchor(record: &LedgerRecord) -> Option<Vec<u32>> {
    let anchor = record.anchor.as_ref()?;
    agent_hq_a09_poc::cgroup::correlate_anchor(anchor, record.anchor_id.as_deref())
}

fn spawn_command_for(
    config: &Config,
    payload: &Value,
    anchor: &Option<String>,
) -> (PathBuf, Vec<String>, Vec<(String, String)>) {
    let ready_path = payload
        .get("ready_path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mode = payload
        .get("fixture_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("park")
        .to_string();
    let kind = payload
        .get("spawn_kind")
        .and_then(|v| v.as_str())
        .unwrap_or("fixture")
        .to_string();
    let cgroup = anchor.clone().unwrap_or_default();
    // With a verified anchor, every workload is routed through the
    // trusted launcher (self-placement before exec). Without one
    // (Option B), the fixture is spawned directly.
    let effective_kind = if anchor.is_some() && kind == "fixture" {
        "launcher_exec".to_string()
    } else {
        kind.clone()
    };
    let mut common: Vec<(String, String)> = vec![("LAUNCHER_CGROUP".into(), cgroup.clone())];
    if anchor.is_none() {
        common.push(("LAUNCHER_NO_GO_WAIT".into(), "1".into()));
    }
    if let Some(wuid) = config.workload_uid {
        common.push(("LAUNCHER_WORKLOAD_UID".into(), wuid.to_string()));
    }
    match effective_kind.as_str() {
        "launcher_only" => {
            common.push(("LAUNCHER_EXEC_WORKLOAD".into(), "0".into()));
            (config.launcher_bin.clone(), vec![ready_path], common)
        }
        "launcher_exec" => {
            common.push(("LAUNCHER_EXEC_WORKLOAD".into(), "1".into()));
            common.push((
                "LAUNCHER_WORKLOAD_BIN".into(),
                config.fixture_bin.to_string_lossy().into_owned(),
            ));
            common.push(("LAUNCHER_WORKLOAD_MODE".into(), mode));
            (config.launcher_bin.clone(), vec![ready_path], common)
        }
        _ => {
            let mut envs = Vec::new();
            if !cgroup.is_empty() {
                envs.push(("A09_ANCHOR_CGROUP".into(), cgroup));
            }
            (config.fixture_bin.clone(), vec![mode, ready_path], envs)
        }
    }
}

fn parse_ready_entries(ready_path: &str) -> Vec<(u32, u64)> {
    let path = std::path::Path::new(ready_path);
    let file = if path.is_dir() {
        path.join("root.ready")
    } else {
        path.to_path_buf()
    };
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for line in text.lines() {
        let mut pid = 0u32;
        let mut starttime = 0u64;
        for token in line.split_whitespace() {
            if let Some(v) = token.strip_prefix("pid=") {
                pid = v.parse().unwrap_or(0);
            } else if let Some(v) = token.strip_prefix("starttime=") {
                starttime = v.parse().unwrap_or(0);
            }
        }
        if pid != 0 && starttime != 0 {
            entries.push((pid, starttime));
        }
    }
    entries
}

struct Parsed {
    msg_type: String,
    request_id: String,
    idempotency_key: String,
    session_id: String,
    workspace_id: String,
    generation: u64,
    deadline_ms: u64,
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
        "SpawnRequest" | "CancelRequest" | "QueryState" | "Ping" => {}
        other => return Err(format!("unknown message type {other}")),
    }
    let request_id = req_str(obj, "request_id")?;
    let idempotency_key = obj
        .get("idempotency_key")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if msg_type == "SpawnRequest" && idempotency_key.is_empty() {
        return Err("SpawnRequest requires idempotency_key".to_string());
    }
    let session_id = obj
        .get("session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let workspace_id = obj
        .get("workspace_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let generation = obj
        .get("execution_generation")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let deadline_ms = obj
        .get("deadline_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let payload = obj.get("payload").cloned().unwrap_or(Value::Object(Map::new()));
    let payload_obj = payload
        .as_object()
        .ok_or_else(|| "payload must be an object".to_string())?;
    let allowed_payload: &[&str] = match msg_type.as_str() {
        "SpawnRequest" => &[
            "fixture_mode",
            "spawn_kind",
            "ready_path",
            "grace_ms",
            "io_timeout_ms",
        ],
        "CancelRequest" => &["grace_ms"],
        "QueryState" => &["idempotency_key"],
        _ => &[],
    };
    for key in payload_obj.keys() {
        if !allowed_payload.contains(&key.as_str()) {
            return Err(format!("unknown payload field {key} for {msg_type}"));
        }
    }
    if msg_type == "SpawnRequest" {
        let mode = payload_obj
            .get("fixture_mode")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "SpawnRequest requires payload.fixture_mode".to_string())?;
        let allowed_modes = [
            "park",
            "park-write",
            "ignore-term",
            "tree1",
            "tree1-write",
            "tree2",
            "orphan",
            "ignore-tree",
            "setsid-tree",
            "setpgid-tree",
            "partial-fail",
            "try-exit-cgroup",
            "try-join-foreign",
        ];
        if !allowed_modes.contains(&mode) {
            return Err(format!("fixture_mode {mode} is not allowed"));
        }
        let kind = payload_obj
            .get("spawn_kind")
            .and_then(|v| v.as_str())
            .unwrap_or("fixture");
        if !["fixture", "launcher_only", "launcher_exec"].contains(&kind) {
            return Err(format!("spawn_kind {kind} is not allowed"));
        }
        req_str(payload_obj, "ready_path")?;
        if session_id.is_empty() || workspace_id.is_empty() {
            return Err("SpawnRequest requires session_id and workspace_id".to_string());
        }
    }
    Ok(Parsed {
        msg_type,
        request_id,
        idempotency_key,
        session_id,
        workspace_id,
        generation,
        deadline_ms,
        payload,
    })
}

fn check_deadline_and_workspace(
    shared: &Shared,
    parsed: &Parsed,
) -> Result<(), Value> {
    if parsed.deadline_ms != 0 && now_ms() > parsed.deadline_ms {
        return Err(err_response(
            &parsed.request_id,
            "DEADLINE_EXCEEDED",
            "request deadline has passed",
        ));
    }
    if !parsed.workspace_id.is_empty()
        && !shared.config.allowed_workspaces.contains(&parsed.workspace_id)
    {
        return Err(err_response(
            &parsed.request_id,
            "INVALID_TARGET",
            "workspace is not registered for this Executor",
        ));
    }
    Ok(())
}

fn record_to_response(
    shared: &Shared,
    record: &LedgerRecord,
    request_id: &str,
) -> Value {
    let recovered_pids = correlate_anchor(record);
    let mut extra = json!({ "request_id": request_id });
    if matches!(
        record.state,
        RecordState::DispatchAttempted | RecordState::ExecPermitted
    ) {
        if let Some(pids) = recovered_pids {
            // Verified live anchor membership only: the observed process
            // is the launcher (self-placed before any workload exec was
            // permitted). Workload execution remains unproven.
            extra["phase"] = Value::String("RECOVERED_OBSERVED".into());
            extra["observed_pids"] = json!(pids);
            extra["launcher_observed"] = Value::Bool(true);
            extra["workload_exec_observed"] = Value::Bool(false);
            extra["workload_started"] = Value::String("UNKNOWN".into());
            extra["owned"] = Value::Bool(false);
            extra["recovery_evidence"] = Value::String("anchor_live_membership_verified".into());
            return record_response(record, extra);
        }
        extra["phase"] = Value::String("UNKNOWN".into());
        extra["launcher_observed"] = Value::Bool(false);
        extra["workload_exec_observed"] = Value::Bool(false);
        extra["workload_started"] = Value::String("UNKNOWN".into());
        extra["owned"] = Value::Bool(false);
        extra["recovery_evidence"] = Value::String("no_verified_anchor".into());
        return record_response(record, extra);
    }
    if record.state == RecordState::Executing {
        // If this incarnation does not own the session, the process is
        // at best observed — never claimed owned.
        let known = shared
            .sessions
            .lock()
            .map(|map| record.session_id.as_ref().map_or(false, |sid| map.contains_key(sid)))
            .unwrap_or(false);
        if !known {
            if let Some(pid) = record.pid {
                if let Ok(Some(info)) = procfs::read_stat_optional(pid) {
                    if Some(info.starttime) == record.starttime && Some(info.session) == record.sid {
                        // Durable EXECUTING identity (pid+starttime+sid
                        // persisted before the crash) re-verified live:
                        // observation is justified, ownership is not —
                        // this incarnation holds no handle/reap rights.
                        extra["phase"] = Value::String("RECOVERED_OBSERVED".into());
                        extra["observed_pids"] = json!([pid]);
                        extra["owned"] = Value::Bool(false);
                        extra["recovery_evidence"] =
                            Value::String("executing_record_identity_verified".into());
                        extra["workload_started"] = Value::String("EXECUTING".into());
                        return record_response(record, extra);
                    }
                }
            }
            extra["phase"] = Value::String("UNKNOWN".into());
            extra["owned"] = Value::Bool(false);
            extra["recovery_evidence"] = Value::String("executing_identity_not_reverified".into());
            return record_response(record, extra);
        }
    }
    record_response(record, extra)
}

async fn wait_for_record_state(
    shared: &Arc<Shared>,
    principal: &str,
    key: &str,
    timeout: Duration,
) -> Option<LedgerRecord> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let current = {
            let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
            ledger.get(principal, key)
        };
        match &current {
            Some(record)
                if !matches!(
                    record.state,
                    RecordState::Prepared
                        | RecordState::DispatchAttempted
                        | RecordState::ExecPermitted
                ) =>
            {
                // EXECUTING is persisted a moment before the winner
                // registers the live session; a concurrent duplicate
                // must observe the owned session, not a recovered one.
                if record.state == RecordState::Executing {
                    let registered = record.session_id.as_ref().map_or(false, |sid| {
                        shared
                            .sessions
                            .lock()
                            .map(|map| map.contains_key(sid))
                            .unwrap_or(false)
                    });
                    if !registered && std::time::Instant::now() < deadline {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        continue;
                    }
                }
                return current;
            }
            _ => {}
        }
        if std::time::Instant::now() >= deadline {
            return current;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn handle_spawn(
    shared: &Arc<Shared>,
    peer: &PeerIdentity,
    parsed: &Parsed,
) -> Value {
    if let Err(response) = check_deadline_and_workspace(shared, parsed) {
        return response;
    }
    // Session-id collision with a different live key is rejected before
    // any dispatch transition.
    {
        let sessions = shared.sessions.lock().expect("sessions mutex poisoned");
        if sessions.contains_key(&parsed.session_id) {
            let existing = shared
                .ledger
                .lock()
                .expect("ledger mutex poisoned")
                .records()
                .into_iter()
                .find(|r| r.session_id.as_deref() == Some(parsed.session_id.as_str()));
            match existing {
                Some(record) if record.key != parsed.idempotency_key => {
                    return err_response(
                        &parsed.request_id,
                        "SESSION_EXISTS",
                        "session_id already bound to a different execution",
                    );
                }
                _ => {}
            }
        }
    }

    maybe_crash(&shared.config, "before_prepared");
    let canonical = canonical_payload(&parsed.payload);
    let hash = payload_hash(&canonical);
    let principal = peer.principal.clone();
    let prepare_outcome = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        if ledger.rollback_detected {
            return err_response(
                &parsed.request_id,
                "ROLLBACK_DETECTED",
                "ledger rollback detected; reconciliation gate required before dispatch",
            );
        }
        match ledger.prepare(&principal, &parsed.idempotency_key, &hash) {
            Ok(outcome) => outcome,
            Err(message) => {
                return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
            }
        }
    };
    let mut record = match prepare_outcome {
        ClaimOutcome::Conflict => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "idempotency key already bound to a different payload",
            );
        }
        ClaimOutcome::New(record) | ClaimOutcome::Existing(record) => record,
    };
    maybe_crash(&shared.config, "after_prepared");

    if record.state != RecordState::Prepared {
        if let Some(done) = wait_for_record_state(
            shared,
            &principal,
            &parsed.idempotency_key,
            Duration::from_secs(5),
        )
        .await
        {
            record = done;
        }
        return record_to_response(shared, &record, &parsed.request_id);
    }

    // Anchor creation precedes the dispatch transition (Option A where
    // the capability gate passed; absence is recorded, never invented).
    // The anchor's durable identity (dev/ino/ctime) is persisted in the
    // same DISPATCH_ATTEMPTED record, binding recovery to this kernel
    // object rather than to a pathname.
    let anchor_pair = create_anchor(&shared.config, &principal, &parsed.idempotency_key);
    let anchor: Option<String> = anchor_pair.as_ref().map(|(path, _id)| path.clone());
    let anchor_id: Option<String> = anchor_pair.as_ref().map(|(_path, id)| id.clone());
    let dispatch = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        match ledger.mark_dispatch_attempted(
            &principal,
            &parsed.idempotency_key,
            anchor.as_deref(),
            anchor_id.as_deref(),
        ) {
            Ok(outcome) => outcome,
            Err(message) => {
                return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
            }
        }
    };
    record = match dispatch {
        DispatchOutcome::Won(record) => record,
        DispatchOutcome::Already(mut record) => {
            if let Some(done) = wait_for_record_state(
                shared,
                &principal,
                &parsed.idempotency_key,
                Duration::from_secs(5),
            )
            .await
            {
                record = done;
            }
            return record_to_response(shared, &record, &parsed.request_id);
        }
        DispatchOutcome::Conflict => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "idempotency key already bound to a different payload",
            );
        }
    };
    maybe_crash(&shared.config, "after_dispatch_before_spawn");

    // Spawn through the supervisor: dedicated session via pre-exec setsid.
    let (exe, args, envs) = spawn_command_for(&shared.config, &parsed.payload, &anchor);
    let mut cmd = Command::new(&exe);
    cmd.args(&args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    for (name, value) in &envs {
        cmd.env(name, value);
    }
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            let _ = shared
                .ledger
                .lock()
                .expect("ledger mutex poisoned")
                .record_terminal(&principal, &parsed.idempotency_key, false, "spawn failed");
            return err_response(
                &parsed.request_id,
                "SPAWN_FAILED",
                &format!("spawn failed: {err}"),
            );
        }
    };
    let root_pid = child.id().unwrap_or(0);
    // Posture readback (polled, mirroring A08): the pre-exec setsid runs
    // in the child between fork and exec, so one immediate read can race
    // it; poll briefly until session/group identity matches the root.
    let posture_deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut posture = procfs::read_stat(root_pid);
    loop {
        let ok = matches!(&posture, Ok(info) if info.session == root_pid as i32 && info.pgrp == root_pid as i32);
        if ok || std::time::Instant::now() >= posture_deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        posture = procfs::read_stat(root_pid);
    }
    let sid_ok = matches!(&posture, Ok(info) if info.session == root_pid as i32 && info.pgrp == root_pid as i32);
    if !sid_ok {
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        let _ = shared
            .ledger
            .lock()
            .expect("ledger mutex poisoned")
            .record_terminal(&principal, &parsed.idempotency_key, false, "spawn posture failed");
        return err_response(
            &parsed.request_id,
            "SPAWN_POSTURE_FAILED",
            "spawned root is not a session/group leader as required",
        );
    }
    let info = posture.expect("posture checked");

    // Universal launcher permission sequence (Option A and launcher_exec
    // Option B alike): membership verification (Option A anchors only)
    // -> durable EXEC_PERMITTED -> go-file -> launcher go-seen barrier
    // -> exec-go -> workload exec -> EXECUTING persistence. Fixture-direct
    // spawns (no launcher) skip this: their permission is the spawn
    // itself, recorded by the EXECUTING transition that follows.
    let ready_dir = parsed
        .payload
        .get("ready_path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let spawn_kind = parsed
        .payload
        .get("spawn_kind")
        .and_then(|v| v.as_str())
        .unwrap_or("fixture")
        .to_string();
    let launcher_gated = anchor.is_some() || spawn_kind == "launcher_exec";
    if let Some(anchor_path) = &anchor {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut verified = false;
        loop {
            let in_procs = std::fs::read_to_string(format!("{anchor_path}/cgroup.procs"))
                .map(|text| text.lines().any(|line| line.trim() == root_pid.to_string()))
                .unwrap_or(false);
            let launcher_joined = std::fs::read_to_string(format!("{ready_dir}/launcher.ready"))
                .map(|text| text.contains("joined=true"))
                .unwrap_or(false);
            if in_procs && launcher_joined {
                verified = true;
                break;
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        if !verified {
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
            let _ = shared
                .ledger
                .lock()
                .expect("ledger mutex poisoned")
                .record_terminal(
                    &principal,
                    &parsed.idempotency_key,
                    false,
                    "anchor membership verification failed",
                );
            return err_response(
                &parsed.request_id,
                "ANCHOR_MEMBERSHIP_FAILED",
                "launcher membership in execution cgroup could not be verified",
            );
        }
        maybe_crash(&shared.config, "after_membership_before_permission");
    }
    if launcher_gated {
        // Durable execution-permission record BEFORE the go-file permits
        // the launcher to exec: after a crash here, recovery can tell
        // "permission granted" from "not yet granted" — while still
        // treating workload execution itself as unproven (UNKNOWN).
        {
            // Scope the std mutex guard to the synchronous ledger call
            // only: holding it across an await would make the handler
            // future non-Send (tokio::spawn requires Send).
            let permitted_result = {
                let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
                ledger.record_exec_permitted(&principal, &parsed.idempotency_key)
            };
            if let Err(message) = permitted_result {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
                return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
            }
        }
        maybe_crash(&shared.config, "after_exec_permitted_before_go");
        // Permit delivery step 1: launcher observes this and signals back.
        let _ = std::fs::write(format!("{ready_dir}/launcher.go"), "go\n");
        // Barrier: wait until the launcher has *seen* the go-file (it then
        // parks before exec). Only after this barrier may exec be allowed.
        {
            let seen_path = format!("{ready_dir}/launcher.go-seen");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut seen = false;
            loop {
                if std::path::Path::new(&seen_path).exists() {
                    seen = true;
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            if !seen {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
                let _ = shared
                    .ledger
                    .lock()
                    .expect("ledger mutex poisoned")
                    .record_terminal(
                        &principal,
                        &parsed.idempotency_key,
                        false,
                        "launcher did not observe go-file",
                    );
                return err_response(
                    &parsed.request_id,
                    "LAUNCHER_GO_NOT_SEEN",
                    "launcher did not signal go-file receipt within bound",
                );
            }
        }
        maybe_crash(&shared.config, "after_go_before_exec");
        // Permit delivery step 2: actual exec permission for the launcher.
        // (Crash hook T33 fires above: go-file delivered and seen, but the
        // launcher is still parked before exec.)
        let _ = std::fs::write(format!("{ready_dir}/launcher.exec-go"), "exec\n");
        // Barrier: wait until the launcher signals it consumed exec-go
        // (exec-go-seen), then crash-test hook, then release it to exec.
        {
            let seen_path = format!("{ready_dir}/launcher.exec-go-seen");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut seen = false;
            loop {
                if std::path::Path::new(&seen_path).exists() {
                    seen = true;
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            if !seen {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
                let _ = shared
                    .ledger
                    .lock()
                    .expect("ledger mutex poisoned")
                    .record_terminal(
                        &principal,
                        &parsed.idempotency_key,
                        false,
                        "launcher did not observe exec-go",
                    );
                return err_response(
                    &parsed.request_id,
                    "LAUNCHER_EXEC_GO_NOT_SEEN",
                    "launcher did not signal exec-go receipt within bound",
                );
            }
        }
        maybe_crash(&shared.config, "after_exec_go_seen_before_release");
        // Permit delivery step 3: release the barrier; exec may now happen.
        let _ = std::fs::write(format!("{ready_dir}/launcher.release-exec"), "release\n");
    }
    maybe_crash(&shared.config, "after_spawn_before_executing");

    let generation = if record.generation == 0 { 1 } else { record.generation };
    let executing = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        match ledger.record_executing(
            &principal,
            &parsed.idempotency_key,
            &parsed.session_id,
            generation,
            root_pid,
            info.starttime,
            info.session,
            info.pgrp,
            anchor.as_deref(),
            anchor_id.as_deref(),
        ) {
            Ok(record) => record,
            Err(message) => {
                return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
            }
        }
    };

    // IO drains (concurrent, separate streams).
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stdout_task = tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe.take() {
            pipe.read_to_end(&mut buf).await?;
        }
        Ok(buf)
    });
    let stderr_task = tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe.take() {
            pipe.read_to_end(&mut buf).await?;
        }
        Ok(buf)
    });

    // Register known descendants from the fixture ready-file (bounded poll).
    let ready_path = parsed
        .payload
        .get("ready_path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut known: Vec<(u32, u64)> = Vec::new();
    {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            known = parse_ready_entries(&ready_path);
            if !known.is_empty() || std::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    let entry = SessionEntry {
        child,
        root_pid,
        sid: info.session,
        starttime: info.starttime,
        generation,
        ledger_principal: principal.clone(),
        ledger_key: parsed.idempotency_key.clone(),
        known,
        stdout_task: Some(stdout_task),
        stderr_task: Some(stderr_task),
        stdout_data: None,
        stderr_data: None,
        direct_exit: None,
        last_report: None,
    };
    {
        let mut sessions = shared.sessions.lock().expect("sessions mutex poisoned");
        sessions.insert(
            parsed.session_id.clone(),
            Arc::new(tokio::sync::Mutex::new(entry)),
        );
    }
    record_to_response(shared, &executing, &parsed.request_id)
}

async fn handle_cancel(
    shared: &Arc<Shared>,
    _peer: &PeerIdentity,
    parsed: &Parsed,
) -> Value {
    if let Err(response) = check_deadline_and_workspace(shared, parsed) {
        return response;
    }
    let entry_arc = {
        let sessions = shared.sessions.lock().expect("sessions mutex poisoned");
        sessions.get(&parsed.session_id).cloned()
    };
    let Some(entry_arc) = entry_arc else {
        return err_response(
            &parsed.request_id,
            "SESSION_NOT_OWNED",
            "session is not owned by this Executor incarnation (recovered paths are observation-only)",
        );
    };
    let mut entry = entry_arc.lock().await;
    if let Some(report) = &entry.last_report {
        if report.get("status").and_then(|v| v.as_str()) == Some("VerifiedCleanWithinSession")
            || report.get("status").and_then(|v| v.as_str()) == Some("Failed")
        {
            return report.clone();
        }
    }
    let grace_ms = parsed
        .payload
        .get("grace_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(2_000)
        .min(5_000);
    let started = std::time::Instant::now();
    let sid = entry.sid;
    let mut hard_fail: Option<String> = None;
    let mut signalled: HashSet<u32> = HashSet::new();

    if let Err(message) = signal_members(sid, libc::SIGTERM, &mut signalled) {
        hard_fail = Some(message);
    }
    // Grace poll.
    let grace_deadline = started + Duration::from_millis(grace_ms);
    let mut direct_exit = entry_try_wait(&mut entry).await.ok().flatten();
    if hard_fail.is_none() {
        loop {
            if direct_exit.is_none() {
                match entry_try_wait(&mut entry).await {
                    Ok(Some(exit)) => direct_exit = Some(exit),
                    Ok(None) => {}
                    Err(err) => {
                        hard_fail = Some(format!("direct try_wait: {err}"));
                        break;
                    }
                }
            }
            let empty = procfs::census_by_sid(sid)
                .map(|m| !m.iter().any(|x| x.is_active()))
                .unwrap_or(false);
            if empty && direct_exit.is_some() {
                break;
            }
            if std::time::Instant::now() >= grace_deadline {
                break;
            }
            if let Err(message) = signal_members(sid, libc::SIGTERM, &mut signalled) {
                hard_fail = Some(message);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    // Force if anything remains.
    if hard_fail.is_none() {
        let remaining = procfs::census_by_sid(sid)
            .map(|m| m.iter().any(|x| x.is_active()))
            .unwrap_or(false)
            || direct_exit.is_none();
        if remaining {
            let mut kill_signalled: HashSet<u32> = HashSet::new();
            if let Err(message) = signal_members(sid, libc::SIGKILL, &mut kill_signalled) {
                hard_fail = Some(message);
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                if direct_exit.is_none() {
                    match entry_try_wait(&mut entry).await {
                        Ok(Some(exit)) => direct_exit = Some(exit),
                        Ok(None) => {}
                        Err(err) => {
                            if hard_fail.is_none() {
                                hard_fail = Some(format!("direct try_wait in force: {err}"));
                            }
                            break;
                        }
                    }
                }
                let empty = procfs::census_by_sid(sid)
                    .map(|m| !m.iter().any(|x| x.is_active()))
                    .unwrap_or(false);
                if empty && direct_exit.is_some() {
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    if hard_fail.is_none() {
                        hard_fail = Some("force termination bound exceeded".to_string());
                    }
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }
    // Bounded reap confirmation.
    if direct_exit.is_none() {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match entry_try_wait(&mut entry).await {
                Ok(Some(exit)) => {
                    direct_exit = Some(exit);
                    break;
                }
                Ok(None) => {
                    if std::time::Instant::now() >= deadline {
                        if hard_fail.is_none() {
                            hard_fail = Some("direct reap bound exceeded".to_string());
                        }
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(err) => {
                    if hard_fail.is_none() {
                        hard_fail = Some(format!("direct reap: {err}"));
                    }
                    break;
                }
            }
        }
    }
    // Session emptiness (zombies recorded separately).
    let (session_empty, zombies) = match procfs::census_by_sid(sid) {
        Ok(members) => {
            let zombies: Vec<u32> = members
                .iter()
                .filter(|m| m.is_zombie())
                .map(|m| m.pid)
                .collect();
            (
                !members.iter().any(|m| m.is_active()),
                zombies,
            )
        }
        Err(err) => {
            if hard_fail.is_none() {
                hard_fail = Some(format!("census at verification: {err}"));
            }
            (false, Vec::new())
        }
    };
    let io_timeout = Duration::from_millis(shared.config.io_timeout_ms);
    let (io_end, io_joined) = entry_finish_io(&mut entry, io_timeout).await;
    let escaped = escaped_pids(&entry, sid);
    let direct_reaped = direct_exit.is_some();
    let status = if hard_fail.is_some() {
        "Failed"
    } else if !escaped.is_empty() {
        "EscapeDetected"
    } else if direct_reaped && session_empty && io_end && io_joined {
        "VerifiedCleanWithinSession"
    } else {
        "CleanupIncomplete"
    };
    if status == "VerifiedCleanWithinSession" {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        let _ = ledger.record_terminal(
            &entry.ledger_principal.clone(),
            &entry.ledger_key.clone(),
            true,
            "VerifiedCleanWithinSession",
        );
    }
    let report = json!({
        "protocol_version": 1,
        "type": "Ack",
        "request_id": parsed.request_id,
        "session_id": parsed.session_id,
        "execution_generation": entry.generation,
        "phase": "CANCELLED",
        "status": status,
        "direct_child_reaped": direct_reaped,
        "session_empty": session_empty,
        "io_end_observed": io_end,
        "io_workers_joined": io_joined,
        "direct_exit": direct_exit,
        "escaped_pids": escaped,
        "zombie_pids": zombies,
        "failure_detail": hard_fail,
        "stdout": entry_stdout(&entry),
        "elapsed_ms": started.elapsed().as_millis() as u64,
    });
    entry.last_report = Some(report.clone());
    report
}

async fn handle_query(
    shared: &Arc<Shared>,
    peer: &PeerIdentity,
    parsed: &Parsed,
) -> Value {
    // By session: live entry path (reap/finish if terminal).
    if !parsed.session_id.is_empty() {
        let entry_arc = {
            let sessions = shared.sessions.lock().expect("sessions mutex poisoned");
            sessions.get(&parsed.session_id).cloned()
        };
        if let Some(entry_arc) = entry_arc {
            let mut entry = entry_arc.lock().await;
            let direct_exit = entry_try_wait(&mut entry).await.ok().flatten();
            let census = procfs::census_by_sid(entry.sid).unwrap_or_default();
            let session_empty = !census.iter().any(|m| m.is_active());
            let (io_end, io_joined) = if direct_exit.is_some() && session_empty {
                entry_finish_io(&mut entry, Duration::from_millis(shared.config.io_timeout_ms)).await
            } else {
                (false, false)
            };
            let escaped = escaped_pids(&entry, entry.sid);
            let status = if direct_exit.is_some() && session_empty && io_end && io_joined {
                "VerifiedCleanWithinSession"
            } else if !escaped.is_empty() {
                "EscapeDetected"
            } else if direct_exit.is_some() {
                "CleanupIncomplete"
            } else {
                "EXECUTING"
            };
            return json!({
                "protocol_version": 1,
                "type": "Ack",
                "request_id": parsed.request_id,
                "session_id": parsed.session_id,
                "execution_generation": entry.generation,
                "phase": status,
                "status": status,
                "direct_child_reaped": direct_exit.is_some(),
                "session_empty": session_empty,
                "io_end_observed": io_end,
                "io_workers_joined": io_joined,
                "direct_exit": direct_exit,
                "escaped_pids": escaped,
                "stdout": entry_stdout(&entry),
                "principal": peer.principal,
            });
        }
    }
    // By idempotency key (ledger path, incl. recovery correlation).
    let key = if !parsed.idempotency_key.is_empty() {
        parsed.idempotency_key.clone()
    } else {
        parsed
            .payload
            .get("idempotency_key")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    if !key.is_empty() {
        let record = {
            let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
            ledger.get(&peer.principal, &key)
        };
        return match record {
            Some(record) => record_to_response(shared, &record, &parsed.request_id),
            None => err_response(&parsed.request_id, "NOT_RECEIVED", "no such idempotency record"),
        };
    }
    err_response(
        &parsed.request_id,
        "INVALID_REQUEST",
        "QueryState requires session_id or idempotency_key",
    )
}

async fn handle_conn(mut stream: UnixStream, shared: Arc<Shared>) {
    let peer = match verify_peer(
        &stream,
        &shared.config.identity_path,
        shared.config.allow_unverified_cgroup,
    ) {
        Ok(peer) => peer,
        Err(err) => {
            eprintln!("[a09-executor] peer rejected: {err}");
            return;
        }
    };
    loop {
        let frame = match agent_hq_a09_poc::framing::read_frame(&mut stream).await {
            Ok(Some(frame)) => frame,
            Ok(None) => return,
            Err(err) => {
                eprintln!("[a09-executor] frame error: {err}");
                return;
            }
        };
        let parsed = match validate_message(&frame) {
            Ok(parsed) => parsed,
            Err(message) => {
                let _ = write_frame(
                    &mut stream,
                    &err_response(
                        frame.get("request_id").and_then(|v| v.as_str()).unwrap_or(""),
                        "INVALID_REQUEST",
                        &message,
                    ),
                )
                .await;
                continue;
            }
        };
        let response = match parsed.msg_type.as_str() {
            "Ping" => json!({
                "protocol_version": 1,
                "type": "Ack",
                "request_id": parsed.request_id,
                "phase": "PONG",
                "principal": peer.principal,
                "cgroup_verified": peer.cgroup_verified,
            }),
            "SpawnRequest" => handle_spawn(&shared, &peer, &parsed).await,
            "CancelRequest" => handle_cancel(&shared, &peer, &parsed).await,
            "QueryState" => handle_query(&shared, &peer, &parsed).await,
            _ => err_response(&parsed.request_id, "INVALID_REQUEST", "unhandled type"),
        };
        if write_frame(&mut stream, &response).await.is_err() {
            return;
        }
    }
}

fn provision_socket(config: &Config) -> io::Result<UnixListener> {
    std::fs::create_dir_all(&config.socket_dir)?;
    {
        let mut perms = std::fs::metadata(&config.socket_dir)?.permissions();
        perms.set_mode(0o710);
        std::fs::set_permissions(&config.socket_dir, perms)?;
    }
    match std::fs::symlink_metadata(&config.socket_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "socket path is a symlink; refusing to bind",
                ));
            }
            if meta.file_type().is_socket() {
                std::fs::remove_file(&config.socket_path)?;
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "socket path exists and is not a socket; refusing to bind",
                ));
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let listener = UnixListener::bind(&config.socket_path)?;
    {
        let mut perms = std::fs::metadata(&config.socket_path)?.permissions();
        perms.set_mode(0o660);
        std::fs::set_permissions(&config.socket_path, perms)?;
    }
    // Post-bind verification: inode stable, modes exact.
    let meta = std::fs::metadata(&config.socket_path)?;
    if !meta.file_type().is_socket() || meta.permissions().mode() & 0o777 != 0o660 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "socket post-bind verification failed",
        ));
    }
    Ok(listener)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env();
    let ledger = Ledger::open(
        &config.ledger_path,
        &config.epoch_path,
        config.retention_ms,
        config.tombstone_ms,
    )
    .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
    ledger
        .verify_lock_ancestry()
        .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
    if ledger.rollback_detected {
        eprintln!("[a09-executor] WARNING: ledger rollback detected (epoch mismatch)");
    }
    let shared = Arc::new(Shared {
        config: config.clone(),
        ledger: std::sync::Mutex::new(ledger),
        sessions: std::sync::Mutex::new(HashMap::new()),
    });

    // Orphan cgroup sweep (Option A roots only): remove anchor dirs
    // created by a crashed previous incarnation that no ledger record
    // references and that hold no live process.
    if let Some(root) = &config.cgroup_root {
        let referenced: HashSet<String> = {
            let ledger = shared.ledger.lock().expect("ledger mutex poisoned");
            ledger
                .records()
                .into_iter()
                .filter_map(|r| r.anchor)
                .collect()
        };
        if let Ok(entries) = std::fs::read_dir(root) {
            for entry in entries.flatten() {
                let path = entry.path();
                let path_str = path.to_string_lossy().into_owned();
                if path.is_dir()
                    && !referenced.contains(&path_str)
                    && !path.join("cgroup.procs").exists()
                {
                    let _ = std::fs::remove_dir_all(&path);
                }
            }
        }
    }

    let listener = provision_socket(&config)?;
    if let Some(ready) = &config.ready_file {
        if let Some(parent) = ready.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(
            ready,
            format!("ready socket={}\n", config.socket_path.display()),
        );
    }
    eprintln!(
        "[a09-executor] listening socket={} ledger_epoch={}",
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
                eprintln!("[a09-executor] accept error: {err}");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}
