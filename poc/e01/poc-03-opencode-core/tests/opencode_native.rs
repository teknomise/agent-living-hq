//! POC03 native OpenCode verification (single sequential scenario):
//!   Phase C: one bounded successful native task (file + checksum).
//!   Phase D: interrupt a running native session, then resume the
//!            SAME native session and finish a file write.
//! No retries on model failure: a timeout or wrong output is a FAIL.
//!
//! Required environment (set by the runbook, never guessed here):
//!   POC03_MODEL            provider/model pinned by the administrator
//!   POC03_OPENCODE_BIN     default /workspace/poc03run/bin/opencode
//!   POC03_OPENCODE_HOME    disposable HOME holding the imported auth
//!                          (default: per-test temp home; a fresh home
//!                          without imported auth will fail closed)

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};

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
    tokio::time::timeout(Duration::from_secs(30), stream.read_to_end(&mut raw))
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
        let Ok(size) = usize::from_str_radix(remaining[..nl].trim(), 16) else {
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

struct Harness {
    dir: PathBuf,
    ipc_dir: PathBuf,
    state_dir: PathBuf,
    workspaces_root: PathBuf,
    home: PathBuf,
    port: u16,
    executor: Option<Child>,
    server: Option<Child>,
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
    async fn start(model: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "poc03-native-{}-{n}",
            std::process::id()
        ));
        let ipc_dir = dir.join("ipc");
        let state_dir = dir.join("state");
        let workspaces_root = dir.join("workspaces");
        std::fs::create_dir_all(&ipc_dir).expect("ipc dir");
        std::fs::create_dir_all(&state_dir).expect("state dir");
        std::fs::create_dir_all(&workspaces_root).expect("workspaces dir");
        let home = std::env::var("POC03_OPENCODE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| dir.join("home"));
        std::fs::create_dir_all(&home).expect("opencode home");
        let identity_file = state_dir.join("cp.identity");
        let opencode_bin = std::env::var("POC03_OPENCODE_BIN")
            .unwrap_or_else(|_| "/workspace/poc03run/bin/opencode".to_string());

        let exec_log = std::fs::File::create(dir.join("executor.log")).expect("executor log");
        let exec_err = exec_log.try_clone().expect("clone log");
        let mut executor = Command::new(bin_env("executor"))
            .env("HOME", &home)
            .env("POC01_SOCKET_DIR", &ipc_dir)
            .env("POC01_LEDGER_PATH", state_dir.join("ledger.jsonl"))
            .env("POC01_EXTERNAL_EPOCH_PATH", state_dir.join("epoch.txt"))
            .env("POC01_CP_IDENTITY_FILE", &identity_file)
            .env("POC01_FIXTURE_BIN", bin_env("fixture"))
            .env("POC01_READY_FILE", dir.join("executor.ready"))
            .env("POC01_SPAWN_COUNT_FILE", state_dir.join("spawn-count.txt"))
            .env("POC01_ALLOW_UNVERIFIED_CGROUP", "1")
            .env("POC03_OPENCODE_BIN", &opencode_bin)
            .env("POC03_MODEL", model)
            .env("POC03_WORKSPACE_ROOT", &workspaces_root)
            .stdout(std::process::Stdio::from(exec_log))
            .stderr(std::process::Stdio::from(exec_err))
            .spawn()
            .expect("spawn executor");
        let t0 = Instant::now();
        let ready_file = dir.join("executor.ready");
        while !ready_file.exists() {
            assert!(t0.elapsed() < Duration::from_secs(30), "executor start timeout");
            if matches!(executor.try_wait(), Ok(Some(_))) {
                panic!("executor exited during startup");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        let port = free_port();
        let log = std::fs::File::create(dir.join("server.log")).expect("server log");
        let err = log.try_clone().expect("clone log");
        let mut server = Command::new(bin_env("server"))
            .env("HOME", &home)
            .env("POC01_HTTP_PORT", port.to_string())
            .env("POC01_SOCKET_DIR", &ipc_dir)
            .env("POC01_CP_IDENTITY_FILE", &identity_file)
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
            if matches!(server.try_wait(), Ok(Some(_))) {
                panic!("server exited during startup");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        Harness {
            dir,
            ipc_dir,
            state_dir,
            workspaces_root,
            home,
            port,
            executor: Some(executor),
            server: Some(server),
        }
    }

    fn make_workspace(&self, name: &str, task: &str) -> PathBuf {
        let ws = self.workspaces_root.join(name);
        std::fs::create_dir_all(&ws).expect("workspace dir");
        std::fs::write(
            ws.join("README.md"),
            "# POC03 synthetic workspace\nThis repository is a disposable fixture created by the Agent HQ POC03 integration test. It contains no real project data.\n",
        )
        .expect("write README");
        std::fs::write(ws.join("TASK.md"), format!("{task}\n")).expect("write TASK");
        let git_ok = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&ws)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        println!("NOTE workspace {name} git_init={git_ok}");
        ws
    }
}

fn sha256sum_of(path: &Path) -> String {
    let out = std::process::Command::new("sha256sum")
        .arg(path)
        .output()
        .expect("run sha256sum");
    assert!(out.status.success(), "sha256sum failed for {}", path.display());
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string()
}

fn session_export(opencode_bin: &str, home: &Path, ws: &Path, native_id: &str) -> String {
    let out = std::process::Command::new(opencode_bin)
        .args(["session", "export", "--sanitize", native_id])
        .env("HOME", home)
        .current_dir(ws)
        .output()
        .expect("run opencode session export");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    println!(
        "NOTE session_export exit={:?} bytes={} contains_native_id={}",
        out.status.code(),
        text.len(),
        text.contains(native_id)
    );
    assert!(
        out.status.success(),
        "session export failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}

async fn wait_query(
    h: &Harness,
    id: &str,
    timeout: Duration,
    mut pred: impl FnMut(&Value) -> bool,
) -> Value {
    let start = Instant::now();
    let mut last = Value::Null;
    let mut last_progress = Instant::now();
    loop {
        let (status, value) = http_json(h.port, "GET", &format!("/executions/{id}"), None).await;
        if status == 200 {
            if pred(&value) {
                return value;
            }
            last = value.clone();
            if last_progress.elapsed() >= Duration::from_secs(30) {
                last_progress = Instant::now();
                println!(
                    "NOTE wait_query {} elapsed_s={} phase={} output_tail_chars={} opencode_session_id={}",
                    id,
                    start.elapsed().as_secs(),
                    value.get("phase").and_then(|p| p.as_str()).unwrap_or("?"),
                    value
                        .get("output_tail")
                        .and_then(|t| t.as_str())
                        .map(|t| t.len())
                        .unwrap_or(0),
                    native_id_of(&value)
                );
            }
        }
        assert!(
            start.elapsed() < timeout,
            "wait_query timeout for {id}; last={last}"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

fn native_id_of(value: &Value) -> String {
    value
        .get("opencode_session_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn poc03_native_success_interrupt_resume() {
    // Empty/unset POC03_MODEL = OpenCode built-in default model
    // (no --model flag passed), per administrator instruction
    // 2026-12-15 to use the built-in free model for this trial.
    let model = std::env::var("POC03_MODEL")
        .unwrap_or_default();
    let model_label = if model.trim().is_empty() {
        "<opencode-builtin-default>"
    } else {
        model.as_str()
    };
    let opencode_bin = std::env::var("POC03_OPENCODE_BIN")
        .unwrap_or_else(|_| "/workspace/poc03run/bin/opencode".to_string());
    println!("NOTE poc03 model={model_label} opencode_bin={opencode_bin}");

    let h = Harness::start(&model).await;

    // ---------- Phase C: one bounded successful native task ----------
    let ws1 = h.make_workspace(
        "ws1",
        "Create a file named output.txt whose entire content is exactly: POC03_OK",
    );
    let (status, spawn1) = http_json(
        h.port,
        "POST",
        "/executions",
        Some(&json!({
            "fixture_mode": "opencode",
            "idempotency_key": "poc03-success-1",
            "model": model,
            "workdir": "ws1",
            "prompt": "Inspect this repository. Read README.md and TASK.md. Create a file named output.txt whose entire content is exactly: POC03_OK",
        })),
    )
    .await;
    assert_eq!(status, 201, "opencode spawn failed: {spawn1}");
    let exec1 = spawn1["session_id"].as_str().expect("session_id").to_string();

    let fin1 = wait_query(&h, &exec1, Duration::from_secs(600), |v| {
        v.get("phase").and_then(|p| p.as_str()) == Some("COMPLETED")
    })
    .await;
    let native1 = native_id_of(&fin1);
    assert!(!native1.is_empty(), "no native session id captured: {fin1}");
    let output_file = ws1.join("output.txt");
    let content1 = std::fs::read_to_string(&output_file)
        .unwrap_or_else(|e| panic!("output.txt missing ({e}); query={fin1}"));
    assert_eq!(content1.trim(), "POC03_OK", "output.txt content mismatch");
    let sha1 = sha256sum_of(&output_file);
    let export1 = session_export(&opencode_bin, &h.home, &ws1, &native1);
    std::fs::write(h.dir.join("evidence-success-export.json"), &export1).ok();
    println!(
        "POC03_EVIDENCE success session_id={exec1} native_session_id={native1} spawn_count={} output_sha256={sha1} export_bytes={}",
        fin1.get("spawn_count").and_then(|v| v.as_u64()).unwrap_or(0),
        export1.len()
    );
    assert_eq!(fin1["spawn_count"], json!(1), "fin1={fin1}");

    // ---------- Phase D: interrupt, then resume same native session ----------
    let ws2 = h.make_workspace(
        "ws2",
        "Run a shell command exactly: sleep 45. Only after it finishes, create should_not_exist.txt.",
    );
    let (status, spawn2) = http_json(
        h.port,
        "POST",
        "/executions",
        Some(&json!({
            "fixture_mode": "opencode",
            "idempotency_key": "poc03-interrupt-1",
            "model": model,
            "workdir": "ws2",
            "prompt": "Run this shell command exactly: sleep 45. Only after the command finishes, create a file named should_not_exist.txt containing: POC03_SHOULD_NOT_FINISH. Do not create the file before the sleep finishes.",
        })),
    )
    .await;
    assert_eq!(status, 201, "interrupt spawn failed: {spawn2}");
    let exec2 = spawn2["session_id"].as_str().expect("session_id").to_string();

    // Wait until the native session actually started, then interrupt.
    let running2 = wait_query(&h, &exec2, Duration::from_secs(180), |v| {
        !native_id_of(v).is_empty()
    })
    .await;
    let native2 = native_id_of(&running2);
    assert_eq!(
        running2["phase"].as_str(),
        Some("RUNNING"),
        "session not running before interrupt: {running2}"
    );
    // Give the model a chance to enter the sleep tool call. This is an
    // observation window only (not an assertion): if the event format
    // does not surface the command text, we still cancel a proven
    // RUNNING session with a captured native id, and record that.
    let mut saw_sleep = false;
    let observe_start = Instant::now();
    while observe_start.elapsed() < Duration::from_secs(25) {
        let (_, q) = http_json(h.port, "GET", &format!("/executions/{exec2}"), None).await;
        if q.get("output_tail")
            .and_then(|t| t.as_str())
            .map(|t| t.contains("sleep"))
            .unwrap_or(false)
        {
            saw_sleep = true;
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    println!("NOTE interrupt observe saw_sleep_in_output={saw_sleep}");

    let (cstatus, cancel) = http_json(
        h.port,
        "POST",
        &format!("/executions/{exec2}/cancel"),
        Some(&json!({"grace_ms": 3000})),
    )
    .await;
    assert_eq!(cstatus, 200, "cancel failed: {cancel}");
    let report = &cancel["report"];
    println!(
        "NOTE interrupt report direct_reaped={} session_empty={} io_workers_joined={} status={}",
        report["direct_child_reaped"],
        report["session_empty"],
        report["io_workers_joined"],
        report["status"]
    );
    assert_eq!(report["direct_child_reaped"], json!(true), "cancel={cancel}");
    assert_eq!(report["session_empty"], json!(true), "cancel={cancel}");
    assert!(
        !ws2.join("should_not_exist.txt").exists(),
        "should_not_exist.txt was created despite interruption"
    );
    let export2 = session_export(&opencode_bin, &h.home, &ws2, &native2);
    std::fs::write(h.dir.join("evidence-interrupt-export.json"), &export2).ok();
    let lower = export2.to_lowercase();
    println!(
        "NOTE interrupt export bytes={} mentions_cancel_or_interrupt={} mentions_error={}",
        export2.len(),
        lower.contains("cancel") || lower.contains("interrupt"),
        lower.contains("error")
    );

    // Resume the SAME native session (new Agent HQ execution, same native id).
    let (status, spawn3) = http_json(
        h.port,
        "POST",
        "/executions",
        Some(&json!({
            "fixture_mode": "opencode",
            "idempotency_key": "poc03-resume-1",
            "model": model,
            "workdir": "ws2",
            "native_session_id": native2,
            "prompt": "Continue in this same session. Create a file named resumed.txt whose entire content is exactly: POC03_RESUMED",
        })),
    )
    .await;
    assert_eq!(status, 201, "resume spawn failed: {spawn3}");
    let exec3 = spawn3["session_id"].as_str().expect("session_id").to_string();
    let fin3 = wait_query(&h, &exec3, Duration::from_secs(600), |v| {
        v.get("phase").and_then(|p| p.as_str()) == Some("COMPLETED")
    })
    .await;
    let native3 = native_id_of(&fin3);
    assert_eq!(native3, native2, "resume native session mismatch: {fin3}");
    let resumed = ws2.join("resumed.txt");
    let content3 = std::fs::read_to_string(&resumed)
        .unwrap_or_else(|e| panic!("resumed.txt missing ({e}); query={fin3}"));
    assert_eq!(content3.trim(), "POC03_RESUMED", "resumed.txt content mismatch");
    let sha3 = sha256sum_of(&resumed);
    println!(
        "POC03_EVIDENCE resume session_id={exec3} native_session_id={native3} spawn_count={} resumed_sha256={sha3}",
        fin3.get("spawn_count").and_then(|v| v.as_u64()).unwrap_or(0)
    );
    assert_eq!(fin3["spawn_count"], json!(3), "fin3={fin3}");
    assert!(
        !ws2.join("should_not_exist.txt").exists(),
        "interrupted sleep task completed after resume unexpectedly"
    );
    println!("POC03 PASS native_success_interrupt_resume");
}
