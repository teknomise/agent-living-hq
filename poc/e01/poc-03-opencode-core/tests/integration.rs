//! POC01.1 integrated tests T01-T05.
//!
//! These spawn the real `agent-hq-server` (Control Plane) and
//! `agent-hq-executor` binaries as separate processes and drive them
//! over HTTP/WebSocket + authenticated Unix-socket IPC exactly as a
//! client would. Run with `--test-threads=1` (see README runbook).
//! Fixtures are synthetic (poc-fixture modes); no OpenCode/provider.

use agent_hq_poc03::framing::{read_frame, write_frame};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};
use tokio::process::{Child, Command};
use tokio_tungstenite::tungstenite::Message;

static COUNTER: AtomicU64 = AtomicU64::new(1);

fn bin_env(name: &str) -> &'static str {
    match name {
        "server" => env!("CARGO_BIN_EXE_agent-hq-server"),
        "executor" => env!("CARGO_BIN_EXE_agent-hq-executor"),
        "fixture" => env!("CARGO_BIN_EXE_poc-fixture"),
        _ => unreachable!(),
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral")
        .local_addr()
        .expect("local addr")
        .port()
}

fn pid_exists(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

fn rss_kb(pid: u32) -> u64 {
    let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/status")) else {
        return 0;
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

fn cpu_ticks(pid: u32) -> u64 {
    let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return 0;
    };
    let Some(close) = text.rfind(')') else {
        return 0;
    };
    let fields: Vec<&str> = text[close + 2..].split_whitespace().collect();
    // fields[0] is overall field 3 (state); utime=14 -> idx 11, stime=15 -> idx 12.
    let utime: u64 = fields.get(11).and_then(|v| v.parse().ok()).unwrap_or(0);
    let stime: u64 = fields.get(12).and_then(|v| v.parse().ok()).unwrap_or(0);
    utime + stime
}

fn dir_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&path) {
                    for entry in entries.flatten() {
                        stack.push(entry.path());
                    }
                }
            } else {
                total += meta.len();
            }
        }
    }
    total
}

struct Harness {
    dir: PathBuf,
    ipc_dir: PathBuf,
    state_dir: PathBuf,
    socket_path: PathBuf,
    identity_file: PathBuf,
    spawn_count_file: PathBuf,
    port: u16,
    executor: Option<Child>,
    server: Option<Child>,
    startup_executor_ms: u128,
    startup_server_ms: u128,
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(mut child) = self.server.take() {
            let _ = child.start_kill();
        }
        if let Some(mut child) = self.executor.take() {
            let _ = child.start_kill();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Harness {
    async fn start(name: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "poc01-{name}-{}-{n}",
            std::process::id()
        ));
        let ipc_dir = dir.join("ipc");
        let state_dir = dir.join("state");
        std::fs::create_dir_all(&ipc_dir).expect("ipc dir");
        std::fs::create_dir_all(&state_dir).expect("state dir");
        let socket_path = ipc_dir.join("executor.sock");
        let identity_file = state_dir.join("cp.identity");
        let spawn_count_file = state_dir.join("spawn-count.txt");

        let t0 = Instant::now();
        let exec_log = std::fs::File::create(dir.join("executor.log")).expect("executor log");
        let exec_err = exec_log.try_clone().expect("clone log");
        let mut executor = Command::new(bin_env("executor"))
            .env("POC01_SOCKET_DIR", &ipc_dir)
            .env("POC01_LEDGER_PATH", state_dir.join("ledger.jsonl"))
            .env("POC01_EXTERNAL_EPOCH_PATH", state_dir.join("epoch.txt"))
            .env("POC01_CP_IDENTITY_FILE", &identity_file)
            .env("POC01_FIXTURE_BIN", bin_env("fixture"))
            .env("POC01_READY_FILE", dir.join("executor.ready"))
            .env("POC01_SPAWN_COUNT_FILE", &spawn_count_file)
            .env("POC01_ALLOW_UNVERIFIED_CGROUP", "1")
            .stdout(std::process::Stdio::from(exec_log))
            .stderr(std::process::Stdio::from(exec_err))
            .spawn()
            .expect("spawn executor");
        // Wait for ready file.
        let ready_file = dir.join("executor.ready");
        while !ready_file.exists() {
            assert!(t0.elapsed() < Duration::from_secs(30), "executor start timeout");
            tokio::time::sleep(Duration::from_millis(100)).await;
            if matches!(executor.try_wait(), Ok(Some(_))) {
                panic!("executor exited during startup; see executor.log");
            }
        }
        let startup_executor_ms = t0.elapsed().as_millis();

        let port = free_port();
        let (server, startup_server_ms) = Self::spawn_server(
            &dir,
            &ipc_dir,
            &identity_file,
            port,
        )
        .await;

        Harness {
            dir,
            ipc_dir,
            state_dir,
            socket_path,
            identity_file,
            spawn_count_file,
            port,
            executor: Some(executor),
            server: Some(server),
            startup_executor_ms,
            startup_server_ms,
        }
    }

    async fn spawn_server(
        dir: &Path,
        ipc_dir: &Path,
        identity_file: &Path,
        port: u16,
    ) -> (Child, u128) {
        let log = std::fs::File::create(dir.join(format!("server-{port}.log")))
            .expect("server log");
        let err = log.try_clone().expect("clone log");
        let mut child = Command::new(bin_env("server"))
            .env("POC01_HTTP_PORT", port.to_string())
            .env("POC01_SOCKET_DIR", ipc_dir)
            .env("POC01_CP_IDENTITY_FILE", identity_file)
            .stdout(std::process::Stdio::from(log))
            .stderr(std::process::Stdio::from(err))
            .spawn()
            .expect("spawn server");
        let t0 = Instant::now();
        loop {
            if http_request(port, "GET", "/healthz", None).await.map(|(s, _)| s) == Ok(200) {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(30), "server start timeout");
            if matches!(child.try_wait(), Ok(Some(_))) {
                panic!("server exited during startup");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        (child, t0.elapsed().as_millis())
    }

    async fn restart_server(&mut self) {
        if let Some(mut old) = self.server.take() {
            let _ = old.start_kill();
            let _ = old.wait().await;
        }
        self.port = free_port();
        let (server, startup_ms) = Self::spawn_server(
            &self.dir,
            &self.ipc_dir,
            &self.identity_file,
            self.port,
        )
        .await;
        self.server = Some(server);
        self.startup_server_ms = startup_ms;
    }

    async fn kill_server_sigkill(&mut self) {
        if let Some(mut child) = self.server.take() {
            // tokio Child::kill sends SIGKILL on Unix.
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }

    fn executor_pid(&self) -> u32 {
        self.executor
            .as_ref()
            .and_then(|c| c.id())
            .expect("executor pid")
    }
    fn server_pid(&self) -> u32 {
        self.server
            .as_ref()
            .and_then(|c| c.id())
            .expect("server pid")
    }
    fn spawn_count(&self) -> String {
        std::fs::read_to_string(&self.spawn_count_file)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }
}

async fn http_request(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, String), String> {
    let body = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|e| e.to_string())?;
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(15), stream.read_to_end(&mut raw))
        .await
        .map_err(|_| "http read timeout".to_string())?
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("malformed http response: {text}"))?;
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("bad status line: {head}"))?;
    let body_text = if head.to_lowercase().contains("transfer-encoding: chunked") {
        decode_chunked(rest)
    } else {
        rest.to_string()
    };
    Ok((status, body_text))
}

fn decode_chunked(rest: &str) -> String {
    let mut out = String::new();
    let mut remaining = rest;
    loop {
        let Some(nl) = remaining.find("\r\n") else {
            return out;
        };
        let size_str = &remaining[..nl];
        let Ok(size) = usize::from_str_radix(size_str.trim(), 16) else {
            return out;
        };
        if size == 0 {
            return out;
        }
        let start = nl + 2;
        let end = (start + size).min(remaining.len());
        out.push_str(&remaining[start..end]);
        remaining = &remaining[end..];
        if let Some(stripped) = remaining.strip_prefix("\r\n") {
            remaining = stripped;
        }
    }
}

async fn http_json(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> (u16, Value) {
    let body_str = body.map(|v| v.to_string());
    let (status, text) = http_request(port, method, path, body_str.as_deref())
        .await
        .unwrap_or_else(|e| panic!("http {method} {path} failed: {e}"));
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, value)
}

async fn spawn_execution(h: &Harness, mode: &str, key: &str) -> (u16, Value) {
    http_json(
        h.port,
        "POST",
        "/executions",
        Some(&json!({"fixture_mode": mode, "idempotency_key": key})),
    )
    .await
}

async fn query_execution(h: &Harness, id: &str) -> (u16, Value) {
    http_json(h.port, "GET", &format!("/executions/{id}"), None).await
}

async fn input_execution(h: &Harness, id: &str, data: &str) -> (u16, Value) {
    http_json(
        h.port,
        "POST",
        &format!("/executions/{id}/input"),
        Some(&json!({"data": data})),
    )
    .await
}

async fn wait_query(
    h: &Harness,
    id: &str,
    timeout: Duration,
    mut pred: impl FnMut(&Value) -> bool,
) -> Value {
    let start = Instant::now();
    let mut last = Value::Null;
    loop {
        let (status, value) = query_execution(h, id).await;
        if status == 200 {
            if pred(&value) {
                return value;
            }
            last = value;
        }
        assert!(
            start.elapsed() < timeout,
            "wait_query timeout for {id}; last={last}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn output_contains(value: &Value, needle: &str) -> bool {
    value
        .get("output_tail")
        .and_then(|v| v.as_str())
        .map(|s| s.contains(needle))
        .unwrap_or(false)
}

fn parse_descendant_pid(value: &Value) -> u32 {
    let tail = value
        .get("output_tail")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    for token in tail.split(|c: char| !c.is_ascii_digit() && c != ':') {
        if let Some(rest) = token.strip_prefix(':') {
            if let Ok(pid) = rest.parse::<u32>() {
                if pid > 1 {
                    return pid;
                }
            }
        }
    }
    panic!("DESCENDANT_PID not found in output_tail: {tail:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_end_to_end_execution() {
    let h = Harness::start("t01").await;
    // WebSocket client first: events for executions spawned afterwards.
    let (mut ws, _) = tokio_tungstenite::connect_async(format!(
        "ws://127.0.0.1:{}/ws",
        h.port
    ))
        .await
        .expect("ws connect");

    let (status, spawn) = spawn_execution(&h, "echo", "t01-key-1").await;
    assert_eq!(status, 201, "spawn failed: {spawn}");
    let id = spawn["session_id"].as_str().expect("session_id").to_string();

    let (istatus, _) = input_execution(&h, &id, "hello-poc01\n").await;
    assert_eq!(istatus, 200);
    // Observe the echo through the WebSocket feed.
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut saw_echo = false;
    while Instant::now() < deadline && !saw_echo {
        match tokio::time::timeout(Duration::from_secs(3), ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                if text.to_string().contains("ECHO:hello-poc01") {
                    saw_echo = true;
                }
            }
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(err))) => panic!("ws error: {err}"),
            Ok(None) => panic!("ws closed early"),
            Err(_) => {}
        }
    }
    assert!(saw_echo, "ECHO not observed over WebSocket");

    let (istatus, _) = input_execution(&h, &id, "exit\n").await;
    assert_eq!(istatus, 200);
    let fin = wait_query(&h, &id, Duration::from_secs(30), |v| {
        v.get("phase").and_then(|p| p.as_str()) == Some("COMPLETED")
    })
    .await;
    assert_eq!(fin["direct_reaped"], json!(true), "final={fin}");
    assert!(output_contains(&fin, "BYE"), "final={fin}");
    assert_eq!(fin["spawn_count"], json!(1), "final={fin}");
    let root_pid = fin["root_pid"].as_u64().expect("root_pid") as u32;
    assert!(!pid_exists(root_pid), "fixture pid {root_pid} still exists");
    println!("T01 PASS execution={id} root_pid={root_pid}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t02_control_plane_restart_independence() {
    let mut h = Harness::start("t02").await;
    let (status, spawn) = spawn_execution(&h, "hold", "t02-key-1").await;
    assert_eq!(status, 201, "spawn failed: {spawn}");
    let id = spawn["session_id"].as_str().expect("session_id").to_string();
    let running = wait_query(&h, &id, Duration::from_secs(15), |v| {
        output_contains(v, "READY")
    })
    .await;
    let root_pid = running["root_pid"].as_u64().expect("root_pid") as u32;
    assert_eq!(h.spawn_count(), "1");

    // Force-kill the Control Plane. Executor + session must survive.
    h.kill_server_sigkill().await;
    let executor_pid = h.executor_pid();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        h.executor
            .as_mut()
            .map(|c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false),
        "executor died with CP"
    );
    assert!(pid_exists(root_pid), "fixture session died with CP");

    // Restart CP as a new process (new identity pin, same IPC socket).
    h.restart_server().await;
    let reconciled = wait_query(&h, &id, Duration::from_secs(15), |v| {
        v.get("phase").and_then(|p| p.as_str()) == Some("RUNNING")
            || v.get("phase").and_then(|p| p.as_str()) == Some("RECONCILED_RUNNING")
    })
    .await;
    assert_eq!(
        reconciled["root_pid"].as_u64().expect("root_pid") as u32,
        root_pid,
        "reconciled session differs: {reconciled}"
    );
    assert_eq!(h.spawn_count(), "1", "duplicate dispatch after CP restart");

    let (istatus, _) = input_execution(&h, &id, "release\n").await;
    assert_eq!(istatus, 200);
    let fin = wait_query(&h, &id, Duration::from_secs(30), |v| {
        v.get("phase").and_then(|p| p.as_str()) == Some("COMPLETED")
    })
    .await;
    assert!(output_contains(&fin, "RELEASED"), "final={fin}");
    assert_eq!(h.spawn_count(), "1", "spawn count changed after release");
    assert!(pid_exists(executor_pid));
    println!("T02 PASS execution={id} root_pid={root_pid} executor_pid={executor_pid}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_unauthorized_request_no_spawn() {
    let h = Harness::start("t03").await;
    assert_eq!(h.spawn_count(), "0");

    // Rogue peer: a direct UDS client that is not the pinned CP. The
    // Executor verifies SO_PEERCRED pid/uid + starttime against the CP
    // pin before reading any frame, so this connection must be dropped
    // without any spawn.
    let mut rogue = UnixStream::connect(&h.socket_path)
        .await
        .expect("rogue connect");
    let rogue_req = json!({
        "protocol_version": 1,
        "type": "SpawnRequest",
        "request_id": "rogue-1",
        "idempotency_key": "rogue-key",
        "session_id": "rogue-session",
        "workspace_id": "poc01-workspace",
        "execution_generation": 1,
        "deadline_ms": 0,
        "payload": {"fixture_mode": "echo"},
    });
    let _ = write_frame(&mut rogue, &rogue_req).await;
    let rogue_outcome = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut rogue)).await;
    let spawned = matches!(rogue_outcome, Ok(Ok(Some(ref v))) if v.get("ok").and_then(|ok| ok.as_bool()) == Some(true));
    assert!(!spawned, "rogue request unexpectedly spawned: {rogue_outcome:?}");
    assert_eq!(h.spawn_count(), "0", "rogue peer caused a spawn");

    // No session/process was created for the rogue identity.
    let (status, _) = query_execution(&h, "rogue-session").await;
    assert_ne!(status, 200, "rogue session unexpectedly queryable");
    assert_eq!(h.spawn_count(), "0");
    println!("T03 PASS rogue rejected, spawn_count=0");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t04_cancellation_and_cleanup() {
    let h = Harness::start("t04").await;
    let (status, spawn) = spawn_execution(&h, "descendant", "t04-key-1").await;
    assert_eq!(status, 201, "spawn failed: {spawn}");
    let id = spawn["session_id"].as_str().expect("session_id").to_string();
    let running = wait_query(&h, &id, Duration::from_secs(15), |v| {
        output_contains(v, "DESCENDANT_PID:")
    })
    .await;
    let root_pid = running["root_pid"].as_u64().expect("root_pid") as u32;
    let descendant_pid = parse_descendant_pid(&running);
    assert!(pid_exists(root_pid) && pid_exists(descendant_pid));

    let t0 = Instant::now();
    let (cstatus, cancel) = http_json(
        h.port,
        "POST",
        &format!("/executions/{id}/cancel"),
        Some(&json!({"grace_ms": 2000})),
    )
    .await;
    assert_eq!(cstatus, 200, "cancel failed: {cancel}");
    let report = &cancel["report"];
    assert_eq!(report["status"], json!("VerifiedCleanWithinSession"), "cancel={cancel}");
    assert_eq!(report["direct_child_reaped"], json!(true), "cancel={cancel}");
    assert_eq!(report["session_empty"], json!(true), "cancel={cancel}");
    assert_eq!(report["io_workers_joined"], json!(true), "cancel={cancel}");
    let cleanup_ms = t0.elapsed().as_millis();

    // Everything is gone: direct child reaped, descendant terminated,
    // session empty, I/O workers joined (report above + /proc probes).
    assert!(!pid_exists(root_pid), "root fixture {root_pid} still exists");
    assert!(
        !pid_exists(descendant_pid),
        "descendant {descendant_pid} still exists"
    );
    let fin = query_execution(&h, &id).await.1;
    assert_eq!(fin["phase"], json!("CANCELLED"), "query after cancel={fin}");
    println!(
        "T04 PASS execution={id} root_pid={root_pid} descendant_pid={descendant_pid} cleanup_ms={cleanup_ms}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t05_resource_measurement() {
    let h = Harness::start("t05").await;
    let executor_pid = h.executor_pid();
    let server_pid = h.server_pid();
    let baseline_rss = rss_kb(executor_pid) + rss_kb(server_pid);

    let (status, spawn) = spawn_execution(&h, "descendant", "t05-key-1").await;
    assert_eq!(status, 201, "spawn failed: {spawn}");
    let id = spawn["session_id"].as_str().expect("session_id").to_string();
    let running = wait_query(&h, &id, Duration::from_secs(15), |v| {
        output_contains(v, "READY")
    })
    .await;
    let root_pid = running["root_pid"].as_u64().expect("root_pid") as u32;

    // Sample peak RSS + CPU delta while the session is held.
    let mut peak_fixture_rss = 0u64;
    let mut peak_census = 0usize;
    let cpu_before = cpu_ticks(executor_pid) + cpu_ticks(root_pid);
    let sample_start = Instant::now();
    while sample_start.elapsed() < Duration::from_secs(1) {
        peak_fixture_rss = peak_fixture_rss.max(rss_kb(root_pid));
        let (_, q) = query_execution(&h, &id).await;
        if let Some(pids) = q.get("census_pids").and_then(|v| v.as_array()) {
            peak_census = peak_census.max(pids.len());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let cpu_after = cpu_ticks(executor_pid) + cpu_ticks(root_pid);
    let cpu_seconds = (cpu_after.saturating_sub(cpu_before)) as f64 / 100.0;

    let t0 = Instant::now();
    let (cstatus, _) = http_json(
        h.port,
        "POST",
        &format!("/executions/{id}/cancel"),
        Some(&json!({"grace_ms": 2000})),
    )
    .await;
    assert_eq!(cstatus, 200);
    let cleanup_ms = t0.elapsed().as_millis();
    let workspace_bytes = dir_bytes(&h.dir);

    println!(
        "RESOURCE_T05 startup_executor_ms={} startup_server_ms={} baseline_rss_kb={} peak_fixture_rss_kb={} cpu_seconds_delta={:.3} peak_census_pids={} workspace_bytes={} cleanup_ms={}",
        h.startup_executor_ms,
        h.startup_server_ms,
        baseline_rss,
        peak_fixture_rss,
        cpu_seconds,
        peak_census,
        workspace_bytes,
        cleanup_ms
    );
    assert!(h.startup_executor_ms > 0 && h.startup_executor_ms < 30_000);
    assert!(baseline_rss > 0, "baseline RSS not measured");
    assert!(peak_fixture_rss > 0, "peak fixture RSS not measured");
    assert!(peak_census >= 2, "expected root+descendant in census, got {peak_census}");
    assert!(workspace_bytes > 0);
    assert!(cleanup_ms < 30_000);
    println!("T05 PASS");
}
