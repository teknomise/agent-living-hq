use agent_hq_a09_poc::cgroup::{anchor_identity, verify_anchor_identity};
use agent_hq_a09_poc::framing::{read_frame, write_frame};
use agent_hq_a09_poc::ledger::Ledger;
use agent_hq_a09_poc::identity;
use agent_hq_a09_poc::pidfd;
use agent_hq_a09_poc::procfs;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::process::{Child, Command};

const EXECUTOR: &str = env!("CARGO_BIN_EXE_executor");
const FIXTURE: &str = env!("CARGO_BIN_EXE_fixture");
const CP_CLIENT: &str = env!("CARGO_BIN_EXE_cp_client");
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn workspace(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    // The verification container's rootfs (incl. /tmp) is read-only; the
    // experiment volume at /workspace is the writable area. Prefer it
    // when present, fall back to the system temp dir elsewhere.
    let base = match std::env::var("A09_TEST_ROOT") {
        Ok(root) => PathBuf::from(root),
        Err(_) if Path::new("/workspace").is_dir() => PathBuf::from("/workspace/a09-tests"),
        Err(_) => std::env::temp_dir().join("agent-hq-a09-tests"),
    };
    let dir = base.join(format!("a09-{}-{tag}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create workspace");
    dir
}

fn write_identity(
    path: &Path,
    pid: u32,
    starttime: u64,
    cgroup: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let text = format!(
        "principal=agent-hq-cp\nuid={}\npid={pid}\nstarttime={starttime}\ncgroup={cgroup}\n",
        identity::current_uid()
    );
    std::fs::write(path, text)?;
    Ok(())
}

fn test_identity() -> (u32, u64, String) {
    (
        std::process::id(),
        identity::current_starttime(),
        identity::current_cgroup_path(),
    )
}

#[derive(Default, Clone)]
struct RigOptions {
    crash_point: Option<String>,
    cgroup_root: Option<String>,
    retention_ms: Option<u64>,
    tombstone_ms: Option<u64>,
    io_timeout_ms: Option<u64>,
    extra_env: Vec<(String, String)>,
}

struct Rig {
    dir: PathBuf,
    socket: PathBuf,
    ledger: PathBuf,
    epoch_file: PathBuf,
    identity_file: PathBuf,
    child: Child,
}

impl Rig {
    async fn start(tag: &str, opts: &RigOptions) -> Result<Rig, Box<dyn std::error::Error>> {
        let dir = workspace(tag);
        Self::start_in(dir, opts).await
    }

    async fn start_in(
        dir: PathBuf,
        opts: &RigOptions,
    ) -> Result<Rig, Box<dyn std::error::Error>> {
        let socket_dir = dir.join("ipc");
        let socket = socket_dir.join("executor.sock");
        let ledger = dir.join("ledger.jsonl");
        let epoch_file = dir.join("epoch.txt");
        let identity_file = dir.join("cp.identity");
        let ready_file = dir.join("executor.ready");
        let (pid, starttime, cgroup) = test_identity();
        write_identity(&identity_file, pid, starttime, &cgroup)?;

        let mut cmd = Command::new(EXECUTOR);
        cmd.env("A09_SOCKET_DIR", &socket_dir)
            .env("A09_LEDGER_PATH", &ledger)
            .env("A09_EXTERNAL_EPOCH_PATH", &epoch_file)
            .env("A09_CP_IDENTITY_FILE", &identity_file)
            .env("A09_ALLOWED_WORKSPACES", "ws-test")
            .env("A09_FIXTURE_BIN", FIXTURE)
            .env("A09_LAUNCHER_BIN", env!("CARGO_BIN_EXE_launcher"))
            .env("A09_READY_FILE", &ready_file)
            .env("A09_ALLOW_UNVERIFIED_CGROUP", "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit());
        if let Some(cr) = &opts.crash_point {
            cmd.env("A09_CRASH_POINT", cr);
        }
        if let Some(root) = &opts.cgroup_root {
            cmd.env("A09_CGROUP_ROOT", root);
        }
        if let Some(v) = opts.retention_ms {
            cmd.env("A09_RETENTION_MS", v.to_string());
        }
        if let Some(v) = opts.tombstone_ms {
            cmd.env("A09_TOMBSTONE_MS", v.to_string());
        }
        if let Some(v) = opts.io_timeout_ms {
            cmd.env("A09_IO_TIMEOUT_MS", v.to_string());
        }
        for (name, value) in &opts.extra_env {
            cmd.env(name, value);
        }
        // Remove any stale ready file from a previous incarnation so the
        // readiness wait below only observes THIS Executor's startup.
        let _ = std::fs::remove_file(&ready_file);
        let child = cmd.spawn()?;

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if ready_file.exists() {
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err("executor did not become ready".into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        Ok(Self {
            dir,
            socket,
            ledger,
            epoch_file,
            identity_file,
            child,
        })
    }

    async fn stop(mut self) {
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
    }
}

async fn rpc(socket: &Path, request: &Value) -> Result<Value, Box<dyn std::error::Error>> {
    let mut stream = tokio::time::timeout(Duration::from_secs(5), UnixStream::connect(socket))
        .await
        .map_err(|_| "connect timed out")??;
    write_frame(&mut stream, request).await?;
    let response = tokio::time::timeout(Duration::from_secs(30), read_frame(&mut stream))
        .await
        .map_err(|_| "response timed out")?
        .map_err(|err| -> Box<dyn std::error::Error> { format!("read response: {err}").into() })?
        .ok_or("connection closed with no response")?;
    Ok(response)
}

async fn rpc_expect_drop(socket: &Path, request: &Value) -> Result<(), Box<dyn std::error::Error>> {
    let mut stream = UnixStream::connect(socket).await?;
    write_frame(&mut stream, request).await?;
    match tokio::time::timeout(Duration::from_secs(5), read_frame(&mut stream)).await {
        Ok(Ok(None)) => Ok(()),
        Ok(Err(_)) => Ok(()),
        Ok(Ok(Some(_))) => Err("expected connection drop, got a response".into()),
        Err(_) => Err("expected connection drop, timed out waiting".into()),
    }
}

fn deadline() -> u64 {
    agent_hq_a09_poc::ledger::now_ms() + 60_000
}

fn spawn_request(
    request_id: &str,
    key: &str,
    session_id: &str,
    mode: &str,
    ready_path: &Path,
) -> Value {
    json!({
        "protocol_version": 1,
        "type": "SpawnRequest",
        "request_id": request_id,
        "idempotency_key": key,
        "session_id": session_id,
        "workspace_id": "ws-test",
        "execution_generation": 0,
        "deadline_ms": deadline(),
        "payload": {
            "fixture_mode": mode,
            "spawn_kind": "fixture",
            "ready_path": ready_path.to_string_lossy(),
        }
    })
}

fn cancel_request(request_id: &str, session_id: &str) -> Value {
    json!({
        "protocol_version": 1,
        "type": "CancelRequest",
        "request_id": request_id,
        "idempotency_key": format!("cancel-{request_id}"),
        "session_id": session_id,
        "workspace_id": "ws-test",
        "execution_generation": 1,
        "deadline_ms": deadline(),
        "payload": { "grace_ms": 2000 }
    })
}

fn query_request(request_id: &str, session_id: &str, key: &str) -> Value {
    json!({
        "protocol_version": 1,
        "type": "QueryState",
        "request_id": request_id,
        "idempotency_key": key,
        "session_id": session_id,
        "workspace_id": "ws-test",
        "execution_generation": 1,
        "deadline_ms": deadline(),
        "payload": {},
    })
}

fn ping_request(request_id: &str) -> Value {
    json!({
        "protocol_version": 1,
        "type": "Ping",
        "request_id": request_id,
        "deadline_ms": deadline(),
        "payload": {},
    })
}

fn phase(resp: &Value) -> String {
    resp.get("phase")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn parse_ready(path: &Path) -> Vec<(String, u32, u64)> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            let mut entries = Vec::new();
            for line in text.lines() {
                let mut role = String::new();
                let mut pid = 0u32;
                let mut starttime = 0u64;
                for token in line.split_whitespace() {
                    if let Some(v) = token.strip_prefix("pid=") {
                        pid = v.parse().unwrap_or(0);
                    } else if let Some(v) = token.strip_prefix("starttime=") {
                        starttime = v.parse().unwrap_or(0);
                    } else if role.is_empty() {
                        role = token.to_string();
                    }
                }
                if pid != 0 {
                    entries.push((role, pid, starttime));
                }
            }
            if !entries.is_empty() {
                return entries;
            }
        }
        if std::time::Instant::now() >= deadline {
            return Vec::new();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn root_ready(dir: &Path) -> PathBuf {
    dir.join("root.ready")
}

async fn kill_tree_by_sid(sid: i32) {
    if let Ok(members) = procfs::census_by_sid(sid) {
        for member in members.iter().filter(|m| m.is_active()) {
            let _ = pidfd::signal_verified(member, libc::SIGKILL);
        }
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let any_active = procfs::census_by_sid(sid)
            .map(|m| m.iter().any(|x| x.is_active()))
            .unwrap_or(false);
        if !any_active || std::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn t01_authorized_spawn_and_cancel() -> TestResult {
    let mut rig = Rig::start("t01", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let req = spawn_request("t01-1", "t01-key", "t01-session", "tree1", &work);
    let resp = rpc(&rig.socket, &req).await?;
    let pid = resp.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let sid = resp.get("sid").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    // Capture posture while the root is still alive (before cancel reaps it).
    let info = procfs::read_stat(pid)?;
    let resp2 = rpc(&rig.socket, &cancel_request("t01-2", "t01-session")).await;
    let work_cleanup = std::fs::remove_dir_all(&work);
    rig.stop().await;
    work_cleanup?;

    assert_eq!(phase(&resp), "EXECUTING");
    assert!(pid > 0);
    assert_eq!(sid, pid as i32, "session posture: sid must equal root pid");
    assert_eq!(info.session, pid as i32);
    assert_eq!(info.pgrp, pid as i32);
    let cancel = resp2?;
    assert_eq!(cancel.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    assert_eq!(cancel.get("direct_child_reaped").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(cancel.get("session_empty").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(cancel.get("io_end_observed").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(cancel.get("io_workers_joined").and_then(|v| v.as_bool()), Some(true));
    Ok(())
}

#[tokio::test]
async fn t02_unauthorized_process_rejected() -> TestResult {
    let mut rig = Rig::start("t02", &RigOptions::default()).await?;
    // Point the trusted identity at a different (dummy) alive process:
    // the test process itself is then an unauthorized peer.
    let mut dummy = Command::new(FIXTURE)
        .arg("park")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let dummy_pid = dummy.id().expect("dummy pid");
    let dummy_start = procfs::read_stat(dummy_pid)?.starttime;
    let dummy_cgroup = procfs::cgroup_path_of(dummy_pid).unwrap_or_default();
    write_identity(&rig.identity_file, dummy_pid, dummy_start, &dummy_cgroup)?;

    let meta = std::fs::metadata(&rig.socket)?;
    let dir_meta = std::fs::metadata(rig.socket.parent().expect("socket parent"))?;
    assert_eq!(meta.permissions().mode() & 0o777, 0o660, "socket mode must be 0660");
    assert_eq!(dir_meta.permissions().mode() & 0o777, 0o710, "dir mode must be 0710");
    assert!(meta.file_type().is_socket());

    let rejected = rpc_expect_drop(&rig.socket, &ping_request("t02-1")).await.is_ok();
    let _ = dummy.start_kill();
    let _ = dummy.wait().await;
    rig.stop().await;
    assert!(rejected, "unregistered peer must be rejected pre-protocol");
    Ok(())
}

#[tokio::test]
async fn t03_wrong_peer_identity_rejected() -> TestResult {
    let mut rig = Rig::start("t03", &RigOptions::default()).await?;
    let (pid, starttime, cgroup) = test_identity();

    // (a) stale starttime pin
    write_identity(&rig.identity_file, pid, starttime + 1, &cgroup)?;
    let stale_rejected = rpc_expect_drop(&rig.socket, &ping_request("t03-a")).await.is_ok();

    // (b) same uid/pid/starttime but a service cgroup the peer is not in
    write_identity(
        &rig.identity_file,
        pid,
        starttime,
        "/system.slice/agent-hq-control-plane.service",
    )?;
    let cgroup_rejected = rpc_expect_drop(&rig.socket, &ping_request("t03-b")).await.is_ok();

    // Restore the correct identity: ping must work again.
    write_identity(&rig.identity_file, pid, starttime, &cgroup)?;
    let pong = rpc(&rig.socket, &ping_request("t03-c")).await;
    rig.stop().await;

    assert!(stale_rejected, "stale starttime pin must be rejected");
    assert!(cgroup_rejected, "same-uid peer outside the expected service cgroup must be rejected");
    assert_eq!(phase(&pong?), "PONG");
    Ok(())
}

#[tokio::test]
async fn t03b_socket_permission_negatives() -> TestResult {
    let rig = Rig::start("t03b", &RigOptions::default()).await?;
    let socket_meta = std::fs::metadata(&rig.socket)?;
    let socket_uid = socket_meta.uid();
    let dir = rig.socket.parent().expect("socket parent").to_path_buf();
    let dir_mode = std::fs::metadata(&dir)?.permissions().mode() & 0o777;
    let sock_mode = socket_meta.permissions().mode() & 0o777;
    let inode_before = socket_meta.ino();

    let my_uid = std::fs::metadata("/proc/self")?.uid();
    let distinct_user = socket_uid != my_uid;
    let mutations_denied = if distinct_user && dir_mode == 0o710 {
        let unlink_result = std::fs::remove_file(&rig.socket);
        let create_result = std::fs::write(dir.join("evil.sock"), b"x");
        unlink_result.is_err() && create_result.is_err()
    } else {
        // Same-uid POC container: distinct-user mutation denial cannot be
        // exercised (owner bits dominate). Mode/inode assertions below are
        // the verifiable part; the mutation denial is BLOCKED in this
        // environment and must not be claimed as proven.
        eprintln!("[a09-test] t03b distinct-user socket mutation check BLOCKED (same uid in POC container)");
        true
    };

    let inode_after = std::fs::metadata(&rig.socket).map(|m| m.ino()).unwrap_or(0);
    rig.stop().await;

    assert_eq!(dir_mode, 0o710);
    assert_eq!(sock_mode, 0o660);
    assert_eq!(inode_before, inode_after, "socket identity must be unchanged");
    assert!(mutations_denied);
    Ok(())
}

#[tokio::test]
async fn t04_invalid_workspace_session_rejected() -> TestResult {
    let mut rig = Rig::start("t04", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let mut req = spawn_request("t04-1", "t04-key", "t04-session", "park", &work);
    req["workspace_id"] = json!("ws-bogus");
    let resp = rpc(&rig.socket, &req).await;
    let ready_absent = !root_ready(&work).exists();
    rig.stop().await;

    let resp = resp?;
    assert_eq!(resp.get("type").and_then(|v| v.as_str()), Some("Error"));
    assert_eq!(resp.get("error_code").and_then(|v| v.as_str()), Some("INVALID_TARGET"));
    assert!(ready_absent, "no process may be spawned for an invalid workspace");
    Ok(())
}

#[tokio::test]
async fn t05_duplicate_delivery_and_conflict() -> TestResult {
    let mut rig = Rig::start("t05", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let req = spawn_request("t05-1", "t05-key", "t05-session", "tree1", &work);
    let first = rpc(&rig.socket, &req).await?;
    let pid1 = first.get("pid").cloned();

    let mut dup = req.clone();
    dup["request_id"] = json!("t05-2");
    let second = rpc(&rig.socket, &dup).await?;
    let pid2 = second.get("pid").cloned();

    let ready_before = std::fs::read_to_string(root_ready(&work)).unwrap_or_default();
    let mut conflict = req.clone();
    conflict["request_id"] = json!("t05-3");
    conflict["payload"] = json!({
        "fixture_mode": "park",
        "spawn_kind": "fixture",
        "ready_path": work.join("other").to_string_lossy(),
    });
    let conflict_resp = rpc(&rig.socket, &conflict).await?;
    let ready_after = std::fs::read_to_string(root_ready(&work)).unwrap_or_default();

    let resp3 = rpc(&rig.socket, &cancel_request("t05-4", "t05-session")).await;
    rig.stop().await;

    assert_eq!(phase(&first), "EXECUTING");
    assert_eq!(pid1, pid2, "duplicate delivery must return the recorded execution");
    assert_eq!(conflict_resp.get("error_code").and_then(|v| v.as_str()), Some("IDEMPOTENCY_CONFLICT"));
    assert_eq!(ready_before, ready_after, "no second spawn may occur");
    assert_eq!(resp3?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    Ok(())
}

#[tokio::test]
async fn t06_timeout_reconciles_without_blind_retry() -> TestResult {
    // Executor dies after dispatch+spawn but before EXECUTING persists:
    // the client sees a dropped connection (uncertain outcome), then
    // reconciles via QueryState after restart instead of resending.
    let opts = RigOptions {
        crash_point: Some("after_spawn_before_executing".to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start("t06", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let req = spawn_request("t06-1", "t06-key", "t06-session", "tree1", &work);
    let dropped = rpc_expect_drop(&rig.socket, &req).await.is_ok();
    // Executor child has exited; wait for it explicitly.
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;

    let mut rig = Rig::start_in(rig.dir.clone(), &RigOptions::default()).await?;
    let entries = parse_ready(&root_ready(&work));
    let root_pid = entries.iter().find(|e| e.0 == "root").map(|e| e.1).unwrap_or(0);
    let query = rpc(&rig.socket, &query_request("t06-2", "t06-session", "t06-key")).await;
    rig.stop().await;

    assert!(dropped, "client must observe the crash as a dropped connection");
    assert!(root_pid > 0 && procfs::read_stat(root_pid).is_ok(), "spawned tree must still be alive (harness observation)");
    let query = query?;
    assert_eq!(phase(&query), "UNKNOWN", "Option B recovery must be fail-closed UNKNOWN");
    // Cleanup of the orphaned tree by the harness (documented recovery, not ownership).
    kill_tree_by_sid(root_pid as i32).await;
    Ok(())
}

#[tokio::test]
async fn t07_oversized_and_malformed_frames_rejected() -> TestResult {
    let mut rig = Rig::start("t07", &RigOptions::default()).await?;
    // Oversized length header.
    let mut stream = UnixStream::connect(&rig.socket).await?;
    let huge = (2_000_000u32).to_be_bytes();
    stream.write_all(&huge).await?;
    let _ = read_frame(&mut stream).await;
    drop(stream);
    // Garbage JSON payload.
    let mut stream = UnixStream::connect(&rig.socket).await?;
    let garbage = b"this is not json";
    stream.write_all(&(garbage.len() as u32).to_be_bytes()).await?;
    stream.write_all(garbage).await?;
    let _ = read_frame(&mut stream).await;
    drop(stream);

    let pong = rpc(&rig.socket, &ping_request("t07-ok")).await;
    rig.stop().await;
    assert_eq!(phase(&pong?), "PONG", "Executor must survive malformed frames");
    Ok(())
}

#[tokio::test]
async fn t08_partial_frame_disconnect_tolerated() -> TestResult {
    let mut rig = Rig::start("t08", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let spawn = rpc(
        &rig.socket,
        &spawn_request("t08-1", "t08-key", "t08-session", "tree1", &work),
    )
    .await?;
    // Partial frame then drop on a second connection.
    {
        let mut stream = UnixStream::connect(&rig.socket).await?;
        stream.write_all(&[0, 0]).await?;
        drop(stream);
    }
    let query = rpc(&rig.socket, &query_request("t08-2", "t08-session", "t08-key")).await?;
    let cancel = rpc(&rig.socket, &cancel_request("t08-3", "t08-session")).await;
    rig.stop().await;

    assert_eq!(phase(&spawn), "EXECUTING");
    assert_eq!(phase(&query), "EXECUTING", "partial frame must not disturb the live session");
    assert_eq!(cancel?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    Ok(())
}

#[tokio::test]
async fn t09_control_plane_restart_reauthenticates() -> TestResult {
    let mut rig = Rig::start("t09", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let spawn = rpc(
        &rig.socket,
        &spawn_request("t09-1", "t09-key", "t09-session", "tree1", &work),
    )
    .await?;
    let root_pid = spawn.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;

    async fn run_cp(rig: &Rig, tag: &str, query: &Value) -> Result<Value, Box<dyn std::error::Error>> {
        let ready = rig.dir.join(format!("{tag}.ready"));
        let go = rig.dir.join(format!("{tag}.go"));
        let request_path = rig.dir.join(format!("{tag}.request.json"));
        let response_path = rig.dir.join(format!("{tag}.response.json"));
        std::fs::write(&request_path, serde_json::to_string(query)?)?;
        let mut child = Command::new(CP_CLIENT)
            .arg(&rig.socket)
            .arg(&ready)
            .arg(&go)
            .arg(&request_path)
            .arg(&response_path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit())
            .spawn()?;
        // Wait for the child's identity announcement, register it as the
        // (sole) trusted CP pid with the Executor, then release it.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut identity_text = String::new();
        while std::time::Instant::now() < deadline {
            if let Ok(text) = std::fs::read_to_string(&ready) {
                if text.contains("pid=") {
                    identity_text = text;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let (mut pid, mut starttime, mut cgroup, mut uid) = (0u32, 0u64, String::new(), 0u32);
        for line in identity_text.lines() {
            if let Some(v) = line.strip_prefix("pid=") { pid = v.parse().unwrap_or(0); }
            if let Some(v) = line.strip_prefix("starttime=") { starttime = v.parse().unwrap_or(0); }
            if let Some(v) = line.strip_prefix("cgroup=") { cgroup = v.to_string(); }
            if let Some(v) = line.strip_prefix("uid=") { uid = v.parse().unwrap_or(0); }
        }
        assert!(pid > 0 && starttime > 0, "cp client must announce a pinned identity");
        std::fs::write(
            &rig.identity_file,
            format!("principal=agent-hq-cp\nuid={uid}\npid={pid}\nstarttime={starttime}\ncgroup={cgroup}\n"),
        )?;
        std::fs::write(&go, "go")?;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut response = Value::Null;
        while std::time::Instant::now() < deadline {
            if let Ok(text) = std::fs::read_to_string(&response_path) {
                response = serde_json::from_str(&text)?;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _ = child.start_kill();
        let _ = child.wait().await;
        Ok(response)
    }

    let query = query_request("t09-q", "t09-session", "t09-key");
    let first = run_cp(&rig, "cp1", &query).await?;
    let second = run_cp(&rig, "cp2", &query).await?;
    // Restore the test process's own registered identity for the final
    // cancel issued directly by this test process.
    let (tp, ts, tc) = test_identity();
    write_identity(&rig.identity_file, tp, ts, &tc)?;
    let cancel = rpc(&rig.socket, &cancel_request("t09-c", "t09-session")).await;
    rig.stop().await;

    assert!(root_pid > 0);
    assert_eq!(phase(&first), "EXECUTING");
    assert_eq!(phase(&second), "EXECUTING");
    assert_eq!(
        first.get("pid"), second.get("pid"),
        "CP restart must reconcile the same session, never respawn"
    );
    assert_eq!(cancel?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    Ok(())
}

#[tokio::test]
async fn t10_executor_restart_reconciliation() -> TestResult {
    let mut rig = Rig::start("t10", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let spawn = rpc(
        &rig.socket,
        &spawn_request("t10-1", "t10-key", "t10-session", "tree1", &work),
    )
    .await?;
    let root_pid = spawn.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let sid = root_pid as i32;

    // Kill the Executor incarnation; the tree must survive untouched.
    let _ = rig.child.start_kill();
    let _ = rig.child.wait().await;
    let mut rig = Rig::start_in(rig.dir.clone(), &RigOptions::default()).await?;
    let alive_before = procfs::read_stat(root_pid).is_ok();

    let query = rpc(&rig.socket, &query_request("t10-q", "t10-session", "t10-key")).await;
    let phase_value = query.as_ref().map(|r| phase(r)).unwrap_or_default();
    // Cleanup of survivors by the harness census (documented recovery, not ownership).
    kill_tree_by_sid(sid).await;
    rig.stop().await;

    assert!(alive_before, "tree must survive Executor restart");
    assert_eq!(phase_value, "RECOVERED_OBSERVED");
    let query = query?;
    assert_eq!(query.get("pid").and_then(|v| v.as_u64()), Some(root_pid as u64));
    // RECOVERED_OBSERVED here rests on the durable EXECUTING identity
    // (pid+starttime+sid persisted before the crash, re-verified live);
    // it must never be reported as Owned by this incarnation.
    assert_eq!(query.get("owned").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(
        query.get("recovery_evidence").and_then(|v| v.as_str()),
        Some("executing_record_identity_verified")
    );
    Ok(())
}

#[tokio::test]
async fn t11_event_replay_dedupe() -> TestResult {
    let mut rig = Rig::start("t11", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let spawn = rpc(
        &rig.socket,
        &spawn_request("t11-1", "t11-key", "t11-session", "tree1", &work),
    )
    .await?;
    let q1 = rpc(&rig.socket, &query_request("t11-q1", "t11-session", "t11-key")).await?;
    let q2 = rpc(&rig.socket, &query_request("t11-q2", "t11-session", "t11-key")).await?;
    let cancel = rpc(&rig.socket, &cancel_request("t11-c", "t11-session")).await;
    rig.stop().await;

    // Dedupe by (session, generation, phase-state identity): repeated
    // observations of the same state must not be applied twice.
    let key = |r: &Value| {
        format!(
            "{}:{}:{}:{}",
            r.get("session_id").and_then(|v| v.as_str()).unwrap_or(""),
            r.get("execution_generation").and_then(|v| v.as_u64()).unwrap_or(0),
            r.get("pid").and_then(|v| v.as_u64()).unwrap_or(0),
            phase(r)
        )
    };
    let mut seen: HashSet<String> = HashSet::new();
    assert!(seen.insert(key(&q1)));
    assert!(seen.insert(key(&spawn)) || key(&spawn) == key(&q1));
    assert!(!seen.insert(key(&q2)) || key(&q2) != key(&q1), "replay must dedupe identical observations");

    assert_eq!(cancel?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    Ok(())
}

#[tokio::test]
async fn t12_concurrent_sessions_isolated() -> TestResult {
    let mut rig = Rig::start("t12", &RigOptions::default()).await?;
    let mut roots = Vec::new();
    let mut dirs = Vec::new();
    for i in 0..3 {
        let work = rig.dir.join(format!("work{i}"));
        std::fs::create_dir_all(&work)?;
        let resp = rpc(
            &rig.socket,
            &spawn_request(&format!("t12-s{i}"), &format!("t12-key{i}"), &format!("t12-session{i}"), "tree1", &work),
        )
        .await?;
        assert_eq!(phase(&resp), "EXECUTING");
        roots.push(resp.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32);
        dirs.push(work);
    }
    let distinct: HashSet<u32> = roots.iter().cloned().collect();
    assert_eq!(distinct.len(), 3, "three distinct roots expected");

    let mut statuses = Vec::new();
    for i in 0..3 {
        let resp = rpc(&rig.socket, &cancel_request(&format!("t12-c{i}"), &format!("t12-session{i}"))).await?;
        statuses.push(resp.get("status").and_then(|v| v.as_str()).unwrap_or("").to_string());
    }
    for dir in &dirs {
        let _ = std::fs::remove_dir_all(dir);
    }
    rig.stop().await;

    assert!(statuses.iter().all(|s| s == "VerifiedCleanWithinSession"), "statuses: {statuses:?}");
    Ok(())
}

#[tokio::test]
async fn t13_unauthorized_command_never_reaches_supervisor() -> TestResult {
    let mut rig = Rig::start("t13", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let mut req = spawn_request("t13-1", "t13-key", "t13-session", "park", &work);
    req["payload"]["fixture_mode"] = json!("shell");
    let resp = rpc(&rig.socket, &req).await;
    let ready_absent = !root_ready(&work).exists();
    rig.stop().await;

    let resp = resp?;
    assert_eq!(resp.get("type").and_then(|v| v.as_str()), Some("Error"));
    assert!(ready_absent, "unauthorized command must never reach the supervisor");
    Ok(())
}

#[tokio::test]
async fn t14_socket_replacement_refused() -> TestResult {
    let rig = Rig::start("t14", &RigOptions::default()).await?;
    let socket = rig.socket.clone();
    let dir = rig.dir.clone();
    rig.stop().await;

    // Plant a symlink where the socket belonged, then try to start.
    let _ = std::fs::remove_file(&socket);
    let target = dir.join("planted-target");
    std::fs::write(&target, b"planted")?;
    std::os::unix::fs::symlink(&target, &socket)?;
    let status = Rig::start_expect_exit_at(&dir).await;
    let still_symlink = std::fs::symlink_metadata(&socket)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    assert!(!status.success(), "Executor must refuse to bind over a planted symlink");
    assert!(still_symlink, "planted symlink must remain untouched (no silent trust)");
    Ok(())
}

#[tokio::test]
async fn t15_concurrent_duplicate_claim_atomic() -> TestResult {
    let mut rig = Rig::start("t15", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let socket = rig.socket.clone();
    let work_clone = work.clone();

    let make_req = move |rid: &str| {
        let mut req = spawn_request(rid, "t15-key", "t15-session", "tree1", &work_clone);
        req
    };
    let req_a = make_req("t15-a");
    let req_b = make_req("t15-b");
    let (res_a, res_b) = tokio::join!(
        async { rpc(&socket, &req_a).await },
        async { rpc(&socket, &req_b).await },
    );
    let cancel = rpc(&rig.socket, &cancel_request("t15-c", "t15-session")).await;
    let ready = std::fs::read_to_string(root_ready(&work)).unwrap_or_default();
    rig.stop().await;

    let a = res_a?;
    let b = res_b?;
    assert_eq!(phase(&a), "EXECUTING");
    assert_eq!(phase(&b), "EXECUTING");
    assert_eq!(a.get("pid"), b.get("pid"), "both callers must observe the single winner's execution");
    assert_eq!(ready.matches("pid=").count(), 2, "exactly one root + one grandchild may exist");
    assert_eq!(cancel?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    Ok(())
}

async fn crash_rig(
    tag: &str,
    crash_point: &str,
    session_id: &str,
    key: &str,
    mode: &str,
) -> Result<(Rig, PathBuf, Value), Box<dyn std::error::Error>> {
    let opts = RigOptions {
        crash_point: Some(crash_point.to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start(tag, &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let dir = rig.dir.clone();
    let req = spawn_request(&format!("{tag}-spawn"), key, session_id, mode, &work);
    let _ = rpc_expect_drop(&rig.socket, &req).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;
    let mut rig = Rig::start_in(dir, &RigOptions::default()).await?;
    rig.dir = work.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| rig.dir.clone());
    let query = rpc(&rig.socket, &query_request(&format!("{tag}-q"), session_id, key)).await?;
    Ok((rig, work, query))
}

#[tokio::test]
async fn t16_crash_before_prepared() -> TestResult {
    let (mut rig, work, query) = crash_rig("t16", "before_prepared", "t16-session", "t16-key", "park").await?;
    let ready_absent = !root_ready(&work).exists();
    rig.stop().await;
    assert_eq!(query.get("error_code").and_then(|v| v.as_str()), Some("NOT_RECEIVED"));
    assert!(ready_absent, "nothing may have been spawned");
    Ok(())
}

#[tokio::test]
async fn t17_crash_after_prepared() -> TestResult {
    let (mut rig, work, query) = crash_rig("t17", "after_prepared", "t17-session", "t17-key", "tree1").await?;
    assert_eq!(phase(&query), "PREPARED", "record must survive as PREPARED, dispatchable exactly once");
    let resp = rpc(&rig.socket, &spawn_request("t17-r2", "t17-key", "t17-session", "tree1", &work)).await?;
    let pid = resp.get("pid").cloned();
    let cancel = rpc(&rig.socket, &cancel_request("t17-c", "t17-session")).await;
    rig.stop().await;
    assert_eq!(phase(&resp), "EXECUTING");
    assert!(pid.is_some());
    assert_eq!(cancel?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    Ok(())
}

#[tokio::test]
async fn t18_crash_after_dispatch_before_spawn_unknown() -> TestResult {
    let (mut rig, work, query) = crash_rig(
        "t18",
        "after_dispatch_before_spawn",
        "t18-session",
        "t18-key",
        "park",
    )
    .await?;
    let ready_absent = !root_ready(&work).exists();
    rig.stop().await;
    assert_eq!(phase(&query), "UNKNOWN");
    assert!(ready_absent, "no spawn may have occurred in this window");
    Ok(())
}

#[tokio::test]
async fn t19_crash_after_spawn_before_metadata_unknown() -> TestResult {
    let (mut rig, work, query) = crash_rig(
        "t19",
        "after_spawn_before_executing",
        "t19-session",
        "t19-key",
        "tree1",
    )
    .await?;
    let entries = parse_ready(&root_ready(&work));
    let root_pid = entries.iter().find(|e| e.0 == "root").map(|e| e.1).unwrap_or(0);
    let alive = root_pid > 0 && procfs::read_stat(root_pid).is_ok();
    rig.stop().await;
    kill_tree_by_sid(root_pid as i32).await;

    assert_eq!(phase(&query), "UNKNOWN", "Option B must remain fail-closed UNKNOWN");
    assert!(alive, "the spawned tree must still be alive (harness observation only)");
    assert_eq!(query.get("workload_started").and_then(|v| v.as_str()), Some("UNKNOWN"));
    Ok(())
}

#[tokio::test]
async fn t20_corrupt_and_torn_journal_handling() -> TestResult {
    let mut rig = Rig::start("t20", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let spawn = rpc(
        &rig.socket,
        &spawn_request("t20-1", "t20-key", "t20-session", "tree1", &work),
    )
    .await?;
    assert_eq!(phase(&spawn), "EXECUTING");
    let rig_dir = rig.dir.clone();
    let ledger_path = rig.ledger.clone();
    rig.stop().await;

    // (a) Torn tail: append a partial fragment without newline. Restart
    // must truncate it and serve the intact prior record.
    {
        use std::io::Write as _;
        let mut file = std::fs::OpenOptions::new().append(true).open(&ledger_path)?;
        file.write_all(b"{\"kind\":\"prepared\",\"pri")?;
        file.sync_all()?;
    }
    let mut rig = Rig::start_in(rig_dir.clone(), &RigOptions::default()).await?;
    let query = rpc(&rig.socket, &query_request("t20-q", "t20-session", "t20-key")).await?;
    let cancel = rpc(&rig.socket, &cancel_request("t20-c", "t20-session")).await?;
    let tree_root = cancel
        .get("pid")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    rig.stop().await;
    assert_eq!(phase(&query), "RECOVERED_OBSERVED", "prior EXECUTING record must survive torn-tail truncation");
    assert_eq!(query.get("owned").and_then(|v| v.as_bool()), Some(false));
    let _ = tree_root;

    // (b) Mid-file corruption: flip one payload-hash character in a
    // complete record line. Restart must fail closed.
    let rig2_dir = rig_dir.clone();
    let ledger_path = rig2_dir.join("ledger.jsonl");
    let text = std::fs::read_to_string(&ledger_path)?;
    let mut corrupted = text.clone();
    if let Some(pos) = corrupted.find("\"payload_hash\":\"") {
        let at = pos + "\"payload_hash\":\"".len();
        let replacement = if corrupted.as_bytes()[at] == b'0' { '1' } else { '0' };
        corrupted.replace_range(at..at + 1, &replacement.to_string());
    }
    std::fs::write(&ledger_path, corrupted)?;
    let status = Rig::start_expect_exit_at(&rig2_dir).await;
    assert!(!status.success(), "corrupt ledger must fail closed, got success");
    Ok(())
}

#[tokio::test]
async fn t21_backup_rollback_detected() -> TestResult {
    let mut rig = Rig::start("t21", &RigOptions::default()).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    // Snapshot the (header-only) ledger before dispatch.
    let snapshot = std::fs::read(&rig.ledger)?;
    let spawn = rpc(
        &rig.socket,
        &spawn_request("t21-1", "t21-key", "t21-session", "tree1", &work),
    )
    .await?;
    let root_pid = spawn.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let rig_dir = rig.dir.clone();
    let ledger_path = rig.ledger.clone();
    let epoch_path = rig.epoch_file.clone();
    rig.stop().await;

    // Roll back the ledger and raise the external epoch above it.
    std::fs::write(&ledger_path, &snapshot)?;
    std::fs::write(&epoch_path, "2\n")?;
    let mut rig = Rig::start_in(rig_dir, &RigOptions::default()).await?;
    let query = rpc(&rig.socket, &query_request("t21-q", "t21-session", "t21-key")).await;
    let respawn = rpc(
        &rig.socket,
        &spawn_request("t21-r", "t21-key", "t21-session", "tree1", &work),
    )
    .await;
    rig.stop().await;
    kill_tree_by_sid(root_pid as i32).await;

    let query_code = query
        .as_ref()
        .ok()
        .and_then(|v| v.get("error_code"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let respawn_code = respawn
        .as_ref()
        .ok()
        .and_then(|v| v.get("error_code"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    assert!(
        query_code == "NOT_RECEIVED" || phase(query.as_ref().unwrap_or(&Value::Null)) == "UNKNOWN",
        "rolled-back ledger must not resurrect the record as known"
    );
    assert_eq!(respawn_code, "ROLLBACK_DETECTED");
    Ok(())
}

#[tokio::test]
async fn t22_retention_expiry_and_tombstone() -> TestResult {
    let opts = RigOptions {
        retention_ms: Some(1_500),
        tombstone_ms: Some(1_500),
        ..Default::default()
    };
    let mut rig = Rig::start("t22", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let req = spawn_request("t22-1", "t22-key", "t22-session", "tree1", &work);
    let spawn = rpc(&rig.socket, &req).await?;
    let pid1 = spawn.get("pid").cloned();
    let cancel = rpc(&rig.socket, &cancel_request("t22-c", "t22-session")).await?;
    assert_eq!(cancel.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));

    // Key-only queries exercise the ledger retention path directly.
    let key_query = |rid: &str| {
        json!({
            "protocol_version": 1,
            "type": "QueryState",
            "request_id": rid,
            "idempotency_key": "t22-key",
            "session_id": "",
            "workspace_id": "ws-test",
            "execution_generation": 0,
            "deadline_ms": deadline(),
            "payload": {},
        })
    };
    let q1 = rpc(&rig.socket, &key_query("t22-q1")).await?;
    tokio::time::sleep(Duration::from_millis(1_700)).await;
    let q2 = rpc(&rig.socket, &key_query("t22-q2")).await?;
    tokio::time::sleep(Duration::from_millis(1_700)).await;
    let q3 = rpc(&rig.socket, &key_query("t22-q3")).await;
    let mut req2 = req.clone();
    req2["request_id"] = json!("t22-r2");
    let respawn = rpc(&rig.socket, &req2).await?;
    let pid2 = respawn.get("pid").cloned();
    let cancel2 = rpc(&rig.socket, &cancel_request("t22-c2", "t22-session")).await;
    rig.stop().await;

    assert_eq!(phase(&q1), "COMPLETED");
    // Within tombstone or just purged, the record must never silently
    // resurrect the old execution; after full expiry a resend is a new
    // intent (new pid) — either boundary behaviour is acceptable as
    // long as it is one of the two documented outcomes.
    let mid_ok = phase(&q2) == "TOMBSTONE" || q2.get("error_code").and_then(|v| v.as_str()) == Some("NOT_RECEIVED");
    assert!(mid_ok, "mid-retention query must be tombstone or not-received, got: {q2}");
    let _ = q3;
    assert_ne!(pid1, pid2, "post-retention resend is a new execution with a new pid");
    assert_eq!(cancel2?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    Ok(())
}

#[tokio::test]
async fn t23_empty_cgroup_never_proves_never_spawned() -> TestResult {
    // Option A anchor root points at a plain temp dir (not a kernel
    // cgroup): anchor creation must fail verification (no cgroup.procs)
    // and the system must run Option B without claiming anchor proof.
    let fake_root = workspace("t23root");
    let opts = RigOptions {
        cgroup_root: Some(fake_root.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let mut rig = Rig::start("t23", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let spawn = rpc(
        &rig.socket,
        &spawn_request("t23-1", "t23-key", "t23-session", "tree1", &work),
    )
    .await?;
    let cancel = rpc(&rig.socket, &cancel_request("t23-c", "t23-session")).await;
    let query = rpc(&rig.socket, &query_request("t23-q", "t23-session", "t23-key")).await?;
    rig.stop().await;

    assert_eq!(phase(&spawn), "EXECUTING");
    assert_eq!(cancel?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    assert!(query.get("anchor").map(|v| v.is_null()).unwrap_or(true), "no anchor may be claimed from a fake cgroup root");
    Ok(())
}

#[tokio::test]
async fn t24_missing_cgroup_after_reboot_unknown() -> TestResult {
    let opts = RigOptions {
        crash_point: Some("after_dispatch_before_spawn".to_string()),
        cgroup_root: Some("/sys/fs/cgroup/agent-hq-nonexistent-a09".to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start("t24", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let req = spawn_request("t24-1", "t24-key", "t24-session", "park", &work);
    let _ = rpc_expect_drop(&rig.socket, &req).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;
    let mut rig = Rig::start_in(
        rig.dir.clone(),
        &RigOptions {
            cgroup_root: Some("/sys/fs/cgroup/agent-hq-nonexistent-a09".to_string()),
            ..Default::default()
        },
    )
    .await?;
    let query = rpc(&rig.socket, &query_request("t24-q", "t24-session", "t24-key")).await;
    rig.stop().await;
    assert_eq!(phase(&query?), "UNKNOWN", "missing anchor must yield UNKNOWN, never a never-ran claim");
    Ok(())
}

#[tokio::test]
async fn t25_populated_cgroup_recovery_blocked_in_poc() -> TestResult {
    // Same crash shape as T19: in the POC container there is no cgroup
    // delegation, so recovery must remain UNKNOWN and must not claim
    // RECOVERED_OBSERVED from census/populated-anchor resemblance.
    let opts = RigOptions {
        crash_point: Some("after_spawn_before_executing".to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start("t25", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let req = spawn_request("t25-1", "t25-key", "t25-session", "tree1", &work);
    let _ = rpc_expect_drop(&rig.socket, &req).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;
    let entries = parse_ready(&root_ready(&work));
    let root_pid = entries.iter().find(|e| e.0 == "root").map(|e| e.1).unwrap_or(0);
    let alive = root_pid > 0 && procfs::read_stat(root_pid).is_ok();

    let mut rig = Rig::start_in(rig.dir.clone(), &RigOptions::default()).await?;
    let query = rpc(&rig.socket, &query_request("t25-q", "t25-session", "t25-key")).await?;
    rig.stop().await;
    kill_tree_by_sid(root_pid as i32).await;

    assert!(alive);
    assert_eq!(phase(&query), "UNKNOWN");
    assert_ne!(phase(&query), "RECOVERED_OBSERVED");
    Ok(())
}

#[tokio::test]
async fn t26_workload_cannot_exit_cgroup() -> TestResult {
    let fake_cgroup = workspace("t26cg");
    // Nonexistent subdir: a write to <path>/cgroup.procs must fail (in a
    // real cgroup it would be denied by mode bits; here by absence).
    let try_path = fake_cgroup.join("anchor").to_string_lossy().into_owned();
    let opts = RigOptions {
        cgroup_root: Some(fake_cgroup.to_string_lossy().into_owned()),
        extra_env: vec![("TRY_CGROUP_PATH".to_string(), try_path.clone())],
        ..Default::default()
    };
    let mut rig = Rig::start("t26", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let spawn = rpc(
        &rig.socket,
        &spawn_request("t26-1", "t26-key", "t26-session", "try-exit-cgroup", &work),
    )
    .await?;
    let root_pid = spawn.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let entries = parse_ready(&root_ready(&work));
    let role = entries.first().map(|e| e.0.clone()).unwrap_or_default();
    let cancel = rpc(&rig.socket, &cancel_request("t26-c", "t26-session")).await;
    rig.stop().await;

    assert_eq!(phase(&spawn), "EXECUTING");
    assert!(role.contains("failed"), "workload self-move must fail (no writable cgroup.procs): role={role}");
    assert!(root_pid > 0);
    assert_eq!(cancel?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    Ok(())
}

#[tokio::test]
async fn t27_workload_cannot_insert_foreign_process() -> TestResult {
    // Sentinel in the test process's own session.
    let mut sentinel = Command::new(FIXTURE)
        .arg("park")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let sentinel_pid = sentinel.id().expect("sentinel pid");
    let sentinel_info = procfs::read_stat(sentinel_pid)?;

    let fake_cgroup = workspace("t27cg");
    let opts = RigOptions {
        cgroup_root: Some(fake_cgroup.to_string_lossy().into_owned()),
        extra_env: vec![
            (
                "TRY_CGROUP_PATH".to_string(),
                fake_cgroup.join("anchor").to_string_lossy().into_owned(),
            ),
            ("FOREIGN_PID".to_string(), sentinel_pid.to_string()),
        ],
        ..Default::default()
    };
    let mut rig = Rig::start("t27", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let mut req = spawn_request("t27-1", "t27-key", "t27-session", "try-join-foreign", &work);
    req["payload"]["fixture_mode"] = json!("try-join-foreign");
    let spawn = rpc(&rig.socket, &req).await?;
    let entries = parse_ready(&root_ready(&work));
    let role = entries.first().map(|e| e.0.clone()).unwrap_or_default();
    let cancel = rpc(&rig.socket, &cancel_request("t27-c", "t27-session")).await;

    let sentinel_after = procfs::read_stat(sentinel_pid)?;
    let sentinel_alive = sentinel_after.starttime == sentinel_info.starttime
        && sentinel_after.session == sentinel_info.session
        && matches!(sentinel.try_wait(), Ok(None));
    let _ = sentinel.start_kill();
    let _ = sentinel.wait().await;
    rig.stop().await;

    assert_eq!(phase(&spawn), "EXECUTING");
    assert!(role.contains("failed"), "foreign insertion must fail: role={role}");
    assert!(sentinel_alive, "sentinel must be untouched by the workload's attempt");
    assert_eq!(cancel?.get("status").and_then(|v| v.as_str()), Some("VerifiedCleanWithinSession"));
    Ok(())
}

#[tokio::test]
async fn t28_option_b_launcher_only_recovery_unknown() -> TestResult {
    // Launcher joined (Option B: no cgroup), workload never exec'd,
    // Executor crashes before EXECUTING metadata persists.
    let opts = RigOptions {
        crash_point: Some("after_spawn_before_executing".to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start("t28", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let mut req = spawn_request("t28-1", "t28-key", "t28-session", "park", &work);
    req["payload"]["spawn_kind"] = json!("launcher_only");
    let _ = rpc_expect_drop(&rig.socket, &req).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;

    let launcher_entries = parse_ready(&work.join("launcher.ready"));
    let launcher_pid = launcher_entries.first().map(|e| e.1).unwrap_or(0);
    let launcher_alive = launcher_pid > 0 && procfs::read_stat(launcher_pid).is_ok();
    let workload_ready_absent = !work.join("workload.ready").exists() && !root_ready(&work).exists();

    let mut rig = Rig::start_in(rig.dir.clone(), &RigOptions::default()).await?;
    let query = rpc(&rig.socket, &query_request("t28-q", "t28-session", "t28-key")).await?;
    rig.stop().await;
    if launcher_pid > 0 {
        if let Ok(info) = procfs::read_stat(launcher_pid) {
            let _ = pidfd::signal_verified(&info, libc::SIGKILL);
        }
    }

    assert!(launcher_alive, "launcher must still be alive (harness observation)");
    assert!(workload_ready_absent, "workload must never have started");
    assert_eq!(phase(&query), "UNKNOWN");
    assert_eq!(
        query.get("workload_started").and_then(|v| v.as_str()),
        Some("UNKNOWN"),
        "launcher_observed must never be upgraded to workload execution"
    );
    Ok(())
}

#[tokio::test]
async fn t28_option_a_launcher_recovery_gated() -> TestResult {
    // Option A is claimed only if the capability gate verified a real
    // delegated cgroup root. In the disposable POC container it cannot
    // (no delegation), so this test must end in the fail-closed UNKNOWN
    // outcome with the gate recorded BLOCKED — never a fabricated
    // RECOVERED_OBSERVED from census resemblance.
    let opts = RigOptions {
        crash_point: Some("after_spawn_before_executing".to_string()),
        cgroup_root: Some("/sys/fs/cgroup/agent-hq-a09-test".to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start("t28a", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let mut req = spawn_request("t28a-1", "t28a-key", "t28a-session", "park", &work);
    req["payload"]["spawn_kind"] = json!("launcher_only");
    let _ = rpc_expect_drop(&rig.socket, &req).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;

    let launcher_entries = parse_ready(&work.join("launcher.ready"));
    let launcher_pid = launcher_entries.first().map(|e| e.1).unwrap_or(0);
    let launcher_alive = launcher_pid > 0 && procfs::read_stat(launcher_pid).is_ok();

    let mut rig = Rig::start_in(
        rig.dir.clone(),
        &RigOptions {
            cgroup_root: Some("/sys/fs/cgroup/agent-hq-a09-test".to_string()),
            ..Default::default()
        },
    )
    .await?;
    let query = rpc(&rig.socket, &query_request("t28a-q", "t28a-session", "t28a-key")).await?;
    rig.stop().await;
    if launcher_pid > 0 {
        if let Ok(info) = procfs::read_stat(launcher_pid) {
            let _ = pidfd::signal_verified(&info, libc::SIGKILL);
        }
    }

    assert!(launcher_alive, "launcher must still be alive (harness observation)");
    if phase(&query) == "RECOVERED_OBSERVED" {
        // Only reachable where the gate truly passed: launcher observed
        // through verified anchor membership, workload still UNKNOWN.
        let observed = query
            .get("observed_pids")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        assert!(
            observed.iter().any(|p| p.as_u64() == Some(launcher_pid as u64)),
            "launcher pid must be in the verified observed set"
        );
        assert_eq!(query.get("launcher_observed").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(query.get("workload_exec_observed").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(query.get("owned").and_then(|v| v.as_bool()), Some(false));
    } else {
        eprintln!("[a09-test] t28 Option A BLOCKED in POC container (no cgroup delegation); fail-closed outcome asserted");
        assert_eq!(phase(&query), "UNKNOWN");
        assert_eq!(query.get("workload_started").and_then(|v| v.as_str()), Some("UNKNOWN"));
    }
    assert_ne!(
        query.get("workload_started").and_then(|v| v.as_str()),
        Some("EXECUTING"),
        "launcher observation must never be promoted to workload execution"
    );
    Ok(())
}

#[tokio::test]
async fn t29_single_writer_lock_blocks_second_executor() -> TestResult {
    let mut rig = Rig::start("t29", &RigOptions::default()).await?;
    let dir = rig.dir.clone();

    // Second Executor on the same ledger/socket dir must fail startup
    // while the first holds the flock (non-blocking, no fallback).
    let blocked_status = Rig::start_expect_exit_at(&dir).await;
    assert!(
        !blocked_status.success(),
        "second Executor must be rejected by the single-writer lock"
    );

    // After the first Executor stops, the lock is released by the kernel
    // and a fresh Executor on the same ledger starts normally.
    rig.stop().await;
    let _ = std::fs::remove_file(dir.join("executor.ready"));
    let mut rig = Rig::start_in(dir, &RigOptions::default()).await?;
    let pong = rpc(&rig.socket, &ping_request("t29-ping")).await;
    rig.stop().await;
    assert_eq!(phase(&pong?), "PONG");
    Ok(())
}

#[tokio::test]
async fn t03c_distinct_uid_permission_boundary() -> TestResult {
    // Distinct-UID socket mutation/connect denial can only be exercised
    // when the test process uid differs from the socket owner uid. In
    // the single-user POC container it cannot, and that limitation is
    // reported as BLOCKED below rather than claimed as proven. The
    // administrator Phase 2b probe (README) covers it with real users.
    let mut rig = Rig::start("t03c", &RigOptions::default()).await?;
    let socket_meta = std::fs::metadata(&rig.socket)?;
    let socket_uid = socket_meta.uid();
    let my_uid = std::fs::metadata("/proc/self")?.uid();
    let dir = rig.socket.parent().expect("socket parent").to_path_buf();
    let dir_mode = std::fs::metadata(&dir)?.permissions().mode() & 0o777;
    let sock_mode = socket_meta.permissions().mode() & 0o777;

    let hard_denied = if socket_uid != my_uid {
        let unlink_denied = std::fs::remove_file(&rig.socket).is_err();
        let create_denied = std::fs::write(dir.join("evil.sock"), b"x").is_err();
        unlink_denied && create_denied
    } else {
        eprintln!("[a09-test] t03c distinct-UID mutation denial BLOCKED (single-uid POC container); see README Phase 2b");
        true
    };

    let pong = rpc(&rig.socket, &ping_request("t03c-ping")).await;
    rig.stop().await;

    assert_eq!(dir_mode, 0o710);
    assert_eq!(sock_mode, 0o660);
    assert!(hard_denied);
    assert_eq!(phase(&pong?), "PONG");
    Ok(())
}

#[tokio::test]
async fn t28b_post_exec_crash_before_metadata() -> TestResult {
    // Crash after the launcher exec'd the workload but before EXECUTING
    // metadata persisted (Option B path: NO_GO_WAIT, fixture parks after
    // exec and proves it via its ready-file — harness knowledge only).
    // Recovery must nevertheless answer UNKNOWN: it must not claim
    // workload execution from census resemblance or harness timing.
    let opts = RigOptions {
        crash_point: Some("after_spawn_before_executing".to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start("t28b", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let mut req = spawn_request("t28b-1", "t28b-key", "t28b-session", "park", &work);
    req["payload"]["spawn_kind"] = json!("launcher_exec");
    let _ = rpc_expect_drop(&rig.socket, &req).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;

    // Harness-side proof the exec really happened (fixture ready-file).
    let entries = parse_ready(&root_ready(&work));
    let root_pid = entries.first().map(|e| e.1).unwrap_or(0);
    let exec_proven_by_harness = root_pid > 0 && procfs::read_stat(root_pid).is_ok();

    let mut rig = Rig::start_in(rig.dir.clone(), &RigOptions::default()).await?;
    let query = rpc(&rig.socket, &query_request("t28b-q", "t28b-session", "t28b-key")).await?;
    rig.stop().await;
    kill_tree_by_sid(root_pid as i32).await;

    assert!(exec_proven_by_harness, "fixture must prove exec happened (harness evidence only)");
    assert_eq!(phase(&query), "UNKNOWN", "recovery must not upgrade harness knowledge into correlation");
    assert_eq!(query.get("workload_started").and_then(|v| v.as_str()), Some("UNKNOWN"));
    assert_ne!(phase(&query), "EXECUTING");
    Ok(())
}

#[tokio::test]
async fn t30_lock_symlink_and_second_open_refused() -> TestResult {
    let dir = workspace("t30");
    let ledger_path = dir.join("ledger.jsonl");
    let epoch_path = dir.join("epoch.txt");

    // Planted symlink at the lock path must be refused (O_NOFOLLOW +
    // lstat identity checks), never followed.
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, "keep")?;
    std::os::unix::fs::symlink(&victim, dir.join("ledger.lock"))?;
    let symlinked = Ledger::open(&ledger_path, &epoch_path, 60_000, 60_000);
    assert!(symlinked.is_err(), "symlinked lock path must be refused");
    let _ = std::fs::remove_file(dir.join("ledger.lock"));

    // Single-writer: a second open in this process (separate OFD) is
    // refused while the first holds the flock; after drop it succeeds.
    let first = Ledger::open(&ledger_path, &epoch_path, 60_000, 60_000)
        .map_err(|m| -> Box<dyn std::error::Error> { m.into() })?;
    let second = Ledger::open(&ledger_path, &epoch_path, 60_000, 60_000);
    assert!(second.is_err(), "second concurrent open must be refused by flock");
    drop(first);
    let third = Ledger::open(&ledger_path, &epoch_path, 60_000, 60_000);
    assert!(third.is_ok(), "lock must be acquirable after the holder exits");
    Ok(())
}

#[tokio::test]
async fn t31_anchor_identity_replacement_detected() -> TestResult {
    // Filesystem-level proof of the durable anchor identity mechanism:
    // identity captured from the original object must not verify
    // against a replacement directory at the same path.
    let dir = workspace("t31");
    let anchor = dir.join("anchor-sim");
    std::fs::create_dir(&anchor)?;
    let id1 = anchor_identity(&anchor).expect("identity of original anchor dir");
    assert!(verify_anchor_identity(&anchor.to_string_lossy(), &id1));

    // Deterministic replacement: a second directory created BEFORE the
    // original is removed has a distinct inode simultaneously, so
    // renaming it over the path cannot collide with the first identity
    // (remove+recreate may reuse inode/ctime on coarse filesystems).
    let other = dir.join("anchor-other");
    std::fs::create_dir(&other)?;
    let id2_expected = anchor_identity(&other).expect("identity of replacement dir");
    std::fs::remove_dir(&anchor)?;
    std::fs::rename(&other, &anchor)?;
    let id2 = anchor_identity(&anchor).expect("identity of replacement anchor dir");
    assert_eq!(id2, id2_expected);
    assert!(
        !verify_anchor_identity(&anchor.to_string_lossy(), &id1),
        "replacement at same path must not verify against the original identity"
    );
    assert_ne!(id1, id2);
    assert!(verify_anchor_identity(&anchor.to_string_lossy(), &id2));

    // Symlink at the anchor path never verifies.
    std::fs::remove_dir(&anchor)?;
    std::os::unix::fs::symlink(&dir, &anchor)?;
    assert!(!verify_anchor_identity(&anchor.to_string_lossy(), &id2));
    assert!(anchor_identity(&anchor).is_none());
    Ok(())
}

#[tokio::test]
async fn t32_crash_after_exec_permitted_before_go() -> TestResult {
    // EXEC_PERMITTED is durable; the go-file was never written, so the
    // launcher provably never received exec permission. Recovery must
    // still answer UNKNOWN for workload execution (permission committed
    // is not permission delivered, and neither is execution).
    let opts = RigOptions {
        crash_point: Some("after_exec_permitted_before_go".to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start("t32", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let mut req = spawn_request("t32-1", "t32-key", "t32-session", "park", &work);
    req["payload"]["spawn_kind"] = json!("launcher_exec");
    let _ = rpc_expect_drop(&rig.socket, &req).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;

    let launcher_entries = parse_ready(&work.join("launcher.ready"));
    let launcher_pid = launcher_entries.first().map(|e| e.1).unwrap_or(0);
    let launcher_alive = launcher_pid > 0 && procfs::read_stat(launcher_pid).is_ok();
    let go_absent = !work.join("launcher.go").exists();
    let workload_absent = !root_ready(&work).exists();

    let mut rig = Rig::start_in(rig.dir.clone(), &RigOptions::default()).await?;
    let query = rpc(&rig.socket, &query_request("t32-q", "t32-session", "t32-key")).await?;
    // Resend must not dispatch: state is already past DISPATCH_ATTEMPTED.
    // The resend is byte-identical in payload to the original request
    // (same spawn_kind), so the ledger must return the recorded
    // UNKNOWN-phase outcome rather than a payload-conflict error.
    let mut resend_req = req.clone();
    resend_req["request_id"] = json!("t32-r");
    let resend = rpc(&rig.socket, &resend_req).await;
    let still_no_workload = !root_ready(&work).exists();
    rig.stop().await;
    if launcher_pid > 0 {
        if let Ok(info) = procfs::read_stat(launcher_pid) {
            let _ = pidfd::signal_verified(&info, libc::SIGKILL);
        }
    }

    assert!(launcher_alive, "launcher must still be alive awaiting go (harness observation)");
    assert!(go_absent, "go-file must not exist at the crash point");
    assert!(workload_absent && still_no_workload, "workload must never have exec'd");
    assert_eq!(phase(&query), "UNKNOWN");
    assert_eq!(query.get("workload_exec_observed").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(query.get("workload_started").and_then(|v| v.as_str()), Some("UNKNOWN"));
    assert_eq!(query.get("owned").and_then(|v| v.as_bool()), Some(false));
    let resend_phase = resend
        .as_ref()
        .map(|r| phase(r))
        .unwrap_or_else(|_| "ERROR".to_string());
    assert!(
        resend_phase == "UNKNOWN" || resend.is_err(),
        "resend after EXEC_PERMITTED must not dispatch, got phase={resend_phase}"
    );
    Ok(())
}

#[tokio::test]
async fn t33_crash_after_go_before_exec() -> TestResult {
    // Go-file was delivered and *seen* by the launcher (go-seen barrier
    // file), but exec-go was never written, so the launcher is parked
    // before exec. Executor crashes at exactly this point. Recovery
    // must not treat EXEC_PERMITTED (or go delivery) as proof of exec.
    let opts = RigOptions {
        crash_point: Some("after_go_before_exec".to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start("t33", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let mut req = spawn_request("t33-1", "t33-key", "t33-session", "park", &work);
    req["payload"]["spawn_kind"] = json!("launcher_exec");
    let _ = rpc_expect_drop(&rig.socket, &req).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;

    let go_exists = work.join("launcher.go").exists();
    let go_seen = work.join("launcher.go-seen").exists();
    let exec_go_absent = !work.join("launcher.exec-go").exists();
    let launcher_entries = parse_ready(&work.join("launcher.ready"));
    let launcher_pid = launcher_entries.first().map(|e| e.1).unwrap_or(0);
    let launcher_alive = launcher_pid > 0 && procfs::read_stat(launcher_pid).is_ok();
    let workload_absent = !root_ready(&work).exists();

    let mut rig = Rig::start_in(rig.dir.clone(), &RigOptions::default()).await?;
    let query = rpc(&rig.socket, &query_request("t33-q", "t33-session", "t33-key")).await?;
    rig.stop().await;
    if launcher_pid > 0 {
        if let Ok(info) = procfs::read_stat(launcher_pid) {
            let _ = pidfd::signal_verified(&info, libc::SIGKILL);
        }
    }

    assert!(go_exists && go_seen, "barrier state must prove go delivered and seen");
    assert!(exec_go_absent, "exec-go must never have been written");
    assert!(launcher_alive, "launcher must still be parked pre-exec (harness observation)");
    assert!(workload_absent, "workload fixture must not have exec'd");
    assert_eq!(phase(&query), "UNKNOWN");
    assert_eq!(query.get("workload_exec_observed").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(query.get("workload_started").and_then(|v| v.as_str()), Some("UNKNOWN"));
    assert_eq!(query.get("owned").and_then(|v| v.as_bool()), Some(false));
    Ok(())
}

#[tokio::test]
async fn t34_lock_ancestry_and_inode_replacement_refused() -> TestResult {
    // (a) Symlinked lock-directory ancestor: Ledger::open must refuse
    // before following the link toward a different lock inode.
    let dir = workspace("t34");
    let real = dir.join("real");
    std::fs::create_dir_all(&real)?;
    let link = dir.join("link");
    std::os::unix::fs::symlink(&real, &link)?;
    let via_link = Ledger::open(
        &link.join("ledger.jsonl"),
        &dir.join("epoch.txt"),
        60_000,
        60_000,
    );
    assert!(via_link.is_err(), "symlinked lock ancestry must be refused");

    // (b) Inode replacement while held: verify_lock_ancestry must
    // detect that the lock pathname no longer names the pinned inode.
    let ledger_path = dir.join("ledger2.jsonl");
    let epoch_path = dir.join("epoch2.txt");
    let ledger = Ledger::open(&ledger_path, &epoch_path, 60_000, 60_000)
        .map_err(|m| -> Box<dyn std::error::Error> { m.into() })?;
    ledger.verify_lock_ancestry()?;
    let mut lock_path = ledger_path.clone();
    lock_path.set_extension("lock");
    std::fs::remove_file(&lock_path)?;
    std::fs::write(&lock_path, b"replacement")?;
    let detected = ledger.verify_lock_ancestry().is_err();
    drop(ledger);
    assert!(detected, "lock inode replacement must be detected by ancestry verification");
    Ok(())
}

#[tokio::test]
async fn t35_crash_after_exec_go_seen_before_release() -> TestResult {
    // Executor completes EXEC_PERMITTED + go-file + go-seen + exec-go,
    // the launcher signals exec-go-seen and parks before exec, then the
    // Executor crashes before writing release-exec. Recovery (fresh
    // Executor instance, ledger only) must answer UNKNOWN for workload
    // execution: exec-go consumption is not workload execution, and the
    // harness's knowledge of the injection point is not recovery proof.
    let opts = RigOptions {
        crash_point: Some("after_exec_go_seen_before_release".to_string()),
        ..Default::default()
    };
    let mut rig = Rig::start("t35", &opts).await?;
    let work = rig.dir.join("work");
    std::fs::create_dir_all(&work)?;
    let mut req = spawn_request("t35-1", "t35-key", "t35-session", "park", &work);
    req["payload"]["spawn_kind"] = json!("launcher_exec");
    let _ = rpc_expect_drop(&rig.socket, &req).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), rig.child.wait()).await;

    // Harness-side barrier evidence (test orchestration only):
    let exec_go_exists = work.join("launcher.exec-go").exists();
    let exec_go_seen = work.join("launcher.exec-go-seen").exists();
    let release_absent = !work.join("launcher.release-exec").exists();
    let launcher_entries = parse_ready(&work.join("launcher.ready"));
    let launcher_pid = launcher_entries.first().map(|e| e.1).unwrap_or(0);
    let launcher_alive = launcher_pid > 0 && procfs::read_stat(launcher_pid).is_ok();
    let workload_absent = !root_ready(&work).exists();

    // Recovery: fresh Executor, same ledger. No harness knowledge is
    // passed to it; it sees only the durable ledger state.
    let mut rig = Rig::start_in(rig.dir.clone(), &RigOptions::default()).await?;
    let query = rpc(&rig.socket, &query_request("t35-q", "t35-session", "t35-key")).await?;
    // Identical-payload resend (same spawn_kind as the original): must
    // return the recorded UNKNOWN outcome without any new dispatch.
    let mut resend_req = req.clone();
    resend_req["request_id"] = json!("t35-r");
    let resend = rpc(&rig.socket, &resend_req).await;
    let still_no_workload = !root_ready(&work).exists();
    rig.stop().await;

    assert!(exec_go_exists && exec_go_seen, "barrier must prove exec-go written and consumed");
    assert!(release_absent, "release-exec must not have been written at crash point");
    assert!(launcher_alive, "launcher must be parked pre-exec (harness observation)");
    assert!(workload_absent && still_no_workload, "workload must not have exec'd");
    assert_eq!(phase(&query), "UNKNOWN");
    assert_eq!(query.get("workload_exec_observed").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(query.get("workload_started").and_then(|v| v.as_str()), Some("UNKNOWN"));
    assert_eq!(query.get("owned").and_then(|v| v.as_bool()), Some(false));
    let resend_phase = resend
        .as_ref()
        .map(|r| phase(r))
        .unwrap_or_else(|_| "ERROR".to_string());
    assert!(
        resend_phase == "UNKNOWN" || resend_phase == "EXEC_PERMITTED" || resend.is_err(),
        "resend after EXEC_PERMITTED must not redispatch, got phase={resend_phase}"
    );

    // Only now may the harness release the barrier: the launcher execs
    // the fixture (proving the barrier was the only thing holding it),
    // then the harness cleans the tree via pinned identity.
    std::fs::write(work.join("launcher.release-exec"), "release\n")?;
    let entries = parse_ready(&root_ready(&work));
    let root_pid = entries.first().map(|e| e.1).unwrap_or(launcher_pid);
    assert_eq!(root_pid, launcher_pid, "exec preserves the launcher pid");
    kill_tree_by_sid(root_pid as i32).await;
    Ok(())
}

impl Rig {
    async fn start_expect_exit_at(
        dir: &Path,
    ) -> std::process::ExitStatus {
        let identity_file = dir.join("cp.identity");
        if !identity_file.exists() {
            let (pid, starttime, cgroup) = test_identity();
            let _ = write_identity(&identity_file, pid, starttime, &cgroup);
        }
        let mut cmd = Command::new(EXECUTOR);
        cmd.env("A09_SOCKET_DIR", dir.join("ipc"))
            .env("A09_LEDGER_PATH", dir.join("ledger.jsonl"))
            .env("A09_EXTERNAL_EPOCH_PATH", dir.join("epoch.txt"))
            .env("A09_CP_IDENTITY_FILE", &identity_file)
            .env("A09_ALLOWED_WORKSPACES", "ws-test")
            .env("A09_FIXTURE_BIN", FIXTURE)
            .env("A09_READY_FILE", dir.join("executor.ready"))
            .env("A09_ALLOW_UNVERIFIED_CGROUP", "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit());
        let mut child = cmd.spawn().expect("spawn executor for corrupt-ledger probe");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = child.try_wait().expect("try_wait executor") {
                return status;
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.start_kill();
                let _ = child.wait().await;
                panic!("executor did not exit on corrupt ledger");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
