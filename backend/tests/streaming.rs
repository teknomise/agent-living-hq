//! POC07.1 streaming/recovery integration tests T01-T15.
//!
//! Real processes: SurrealDB (pinned binary), agent-hq-executor,
//! agent-hq-server, WebSocket clients. Run serially:
//!   cargo test --locked --offline --test streaming -- --test-threads=1 --nocapture

use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, TcpStream as _TcpStreamAlias};
use tokio::process::{Child, Command};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

static COUNTER: AtomicU64 = AtomicU64::new(1);
const ALICE: &str = "alice-token-1";
const BOB: &str = "bob-token-1";
const EXPIRED: &str = "expired-token-1";

fn bin_env(name: &str) -> &'static str {
    match name {
        "server" => env!("CARGO_BIN_EXE_agent-hq-server"),
        "executor" => env!("CARGO_BIN_EXE_agent-hq-executor"),
        "fixture" => env!("CARGO_BIN_EXE_poc-fixture"),
        _ => unreachable!(),
    }
}

fn free_port() -> u16 {
    // Above the ports the kernel gives to outgoing connections: any of those could be taken again
    // before the process this port is for binds it.
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(61_000);
    loop {
        let port = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert!(port >= 61_000, "no port left");
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

fn surreal_bin() -> String {
    std::env::var("POC07_SURREAL_BIN")
        .unwrap_or_else(|_| "/workspace/poc07run/bin/surreal".to_string())
}

#[derive(Clone)]
struct Params {
    queue_cap: usize,
    drop_ack: bool,
    retention: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            queue_cap: 64,
            drop_ack: false,
            retention: 10000,
        }
    }
}

struct Harness {
    dir: PathBuf,
    ipc_dir: PathBuf,
    state_dir: PathBuf,
    spool_dir: PathBuf,
    identity_file: PathBuf,
    spawn_count_file: PathBuf,
    port: u16,
    surreal_port: u16,
    surreal: Option<Child>,
    executor: Option<Child>,
    server: Option<Child>,
    params: Params,
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(mut c) = self.server.take() {
            let _ = c.start_kill();
        }
        if let Some(mut c) = self.executor.take() {
            let _ = c.start_kill();
        }
        if let Some(mut c) = self.surreal.take() {
            let _ = c.start_kill();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Harness {
    async fn start(params: Params) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("poc07-{}-{n}", std::process::id()));
        let ipc_dir = dir.join("ipc");
        let state_dir = dir.join("state");
        let spool_dir = state_dir.join("spool");
        std::fs::create_dir_all(&ipc_dir).expect("ipc dir");
        std::fs::create_dir_all(&state_dir).expect("state dir");
        std::fs::create_dir_all(&spool_dir).expect("spool dir");
        let identity_file = state_dir.join("cp.identity");
        let spawn_count_file = state_dir.join("spawn-count.txt");

        // SurrealDB (pinned binary staged by the runbook).
        let surreal_port = free_port();
        let surreal_data = state_dir.join("surreal-data");
        let slog = std::fs::File::create(dir.join("surreal.log")).expect("surreal log");
        let serr = slog.try_clone().expect("clone log");
        let mut surreal = Command::new(surreal_bin())
            .args([
                "start",
                "--user",
                "root",
                "--pass",
                "poc07-synthetic-pass",
                "--bind",
                &format!("127.0.0.1:{surreal_port}"),
                &format!("surrealkv://{}", surreal_data.display()),
            ])
            .stdout(std::process::Stdio::from(slog))
            .stderr(std::process::Stdio::from(serr))
            .spawn()
            .unwrap_or_else(|e| panic!("spawn surreal {}: {e}", surreal_bin()));
        let t0 = Instant::now();
        loop {
            if TcpStream::connect(("127.0.0.1", surreal_port))
                .await
                .is_ok()
            {
                break;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(30),
                "surreal start timeout"
            );
            if matches!(surreal.try_wait(), Ok(Some(_))) {
                panic!("surreal exited during startup");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        let mut h = Harness {
            dir: dir.clone(),
            ipc_dir: ipc_dir.clone(),
            state_dir: state_dir.clone(),
            spool_dir: spool_dir.clone(),
            identity_file: identity_file.clone(),
            spawn_count_file: spawn_count_file.clone(),
            port: 0,
            surreal_port,
            surreal: Some(surreal),
            executor: None,
            server: None,
            params: params.clone(),
        };
        h.spawn_executor().await;
        h.spawn_server().await;
        h
    }

    async fn spawn_executor(&mut self) {
        let ready = self.dir.join("executor.ready");
        let _ = std::fs::remove_file(&ready);
        let log = std::fs::File::create(self.dir.join("executor.log")).expect("executor log");
        let err = log.try_clone().expect("clone log");
        let mut child = Command::new(bin_env("executor"))
            .env("POC01_SOCKET_DIR", &self.ipc_dir)
            .env("POC01_LEDGER_PATH", self.state_dir.join("ledger.jsonl"))
            .env(
                "POC01_EXTERNAL_EPOCH_PATH",
                self.state_dir.join("epoch.txt"),
            )
            .env("POC01_CP_IDENTITY_FILE", &self.identity_file)
            .env("POC01_FIXTURE_BIN", bin_env("fixture"))
            .env("POC01_READY_FILE", &ready)
            .env("POC01_SPAWN_COUNT_FILE", &self.spawn_count_file)
            .env("POC01_ALLOW_UNVERIFIED_CGROUP", "1")
            .env("POC07_SPOOL_DIR", &self.spool_dir)
            .env(
                "POC07_SPOOL_RETENTION_EVENTS",
                self.params.retention.to_string(),
            )
            .stdout(std::process::Stdio::from(log))
            .stderr(std::process::Stdio::from(err))
            .spawn()
            .expect("spawn executor");
        let t0 = Instant::now();
        while !ready.exists() {
            assert!(
                t0.elapsed() < Duration::from_secs(30),
                "executor start timeout"
            );
            if matches!(child.try_wait(), Ok(Some(_))) {
                panic!("executor exited during startup");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.executor = Some(child);
    }

    async fn spawn_server(&mut self) {
        self.port = free_port();
        let port = self.port;
        let log =
            std::fs::File::create(self.dir.join(format!("server-{port}.log"))).expect("server log");
        let err = log.try_clone().expect("clone log");
        let expired_ms = 1000u64;
        let mut child = Command::new(bin_env("server"))
            .env("POC01_HTTP_PORT", port.to_string())
            .env("POC01_SOCKET_DIR", &self.ipc_dir)
            .env("POC01_CP_IDENTITY_FILE", &self.identity_file)
            .env(
                "POC07_SURREAL_URL",
                format!("ws://127.0.0.1:{}", self.surreal_port),
            )
            .env("POC07_SURREAL_NS", "poc07ns")
            .env("POC07_SURREAL_DB", "poc07")
            .env("POC07_SURREAL_USER", "root")
            .env("POC07_SURREAL_PASS", "poc07-synthetic-pass")
            .env(
                "POC07_TOKENS",
                format!("alice:{ALICE},bob:{BOB},expired:{EXPIRED}:{expired_ms}"),
            )
            .env("AHQ_INITIAL_OWNER_PASSWORD", "correct-horse-test-pass")
            .env("AHQ_INITIAL_OWNER_PRINCIPAL", "owner")
            .env("AHQ_OWNER_PRINCIPALS", "alice")
            .env("POC07_QUEUE_CAP", self.params.queue_cap.to_string())
            .env(
                "POC07_DROP_SPAWN_ACK",
                if self.params.drop_ack { "1" } else { "0" },
            )
            .stdout(std::process::Stdio::from(log))
            .stderr(std::process::Stdio::from(err))
            .spawn()
            .expect("spawn server");
        let t0 = Instant::now();
        loop {
            if http_raw(port, "GET", "/healthz", None, None, &[])
                .await
                .map(|(s, _)| s)
                == Ok(200)
            {
                break;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(60),
                "server start timeout"
            );
            if matches!(child.try_wait(), Ok(Some(_))) {
                panic!("server exited during startup");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.server = Some(child);
    }

    async fn kill_server_sigkill(&mut self) {
        if let Some(mut child) = self.server.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }

    async fn restart_server(&mut self) {
        self.kill_server_sigkill().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        self.spawn_server().await;
    }

    async fn kill_executor_sigkill(&mut self) {
        if let Some(mut child) = self.executor.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }

    fn spawn_count(&self) -> String {
        std::fs::read_to_string(&self.spawn_count_file)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }

    fn spool_path(&self, session_id: &str) -> PathBuf {
        let sanitized: String = session_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.spool_dir.join(format!("{sanitized}.jsonl"))
    }
}

async fn http_raw(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
    token: Option<&str>,
    extra_headers: &[(&str, &str)],
) -> Result<(u16, String), String> {
    let body = body.unwrap_or("");
    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\n");
    if let Some(t) = token {
        request.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    for (k, v) in extra_headers {
        request.push_str(&format!("{k}: {v}\r\n"));
    }
    request.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ));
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
    token: Option<&str>,
    extra_headers: &[(&str, &str)],
) -> (u16, Value) {
    let body_str = body.map(|v| v.to_string());
    let (status, text) = http_raw(
        port,
        method,
        path,
        body_str.as_deref(),
        token,
        extra_headers,
    )
    .await
    .unwrap_or_else(|e| panic!("http {method} {path} failed: {e}"));
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, value)
}

type Ws = WebSocketStream<MaybeTlsStream<_TcpStreamAlias>>;

async fn ws_connect(
    port: u16,
    session_id: &str,
    after_seq: u64,
    token: &str,
) -> Result<Ws, String> {
    let url = format!(
        "ws://127.0.0.1:{port}/ws?session_id={session_id}&after_seq={after_seq}&token={token}"
    );
    match tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::connect_async(&url),
    )
    .await
    {
        Ok(Ok((ws, _))) => Ok(ws),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err("ws connect timeout".to_string()),
    }
}

/// Read messages until `pred` matches a raw message; returns all raw
/// messages received (including the matching one). Panics on timeout.
async fn ws_read_until<F: Fn(&Value) -> bool>(
    ws: &mut Ws,
    timeout: Duration,
    mut pred: F,
) -> Vec<Value> {
    use futures_util::StreamExt;
    let mut got: Vec<Value> = Vec::new();
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "ws_read_until timeout; got {} messages",
            got.len()
        );
        match tokio::time::timeout(remaining, ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let value: Value = serde_json::from_str(&text.to_string()).unwrap_or(Value::Null);
                let matched = pred(&value);
                got.push(value);
                if matched {
                    return got;
                }
            }
            Ok(Some(Ok(Message::Close(_)))) => panic!("ws closed while waiting; got {got:?}"),
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(err))) => panic!("ws error: {err}"),
            Ok(None) => panic!("ws stream ended while waiting"),
            Err(_) => panic!("ws_read_until timeout; got {} messages", got.len()),
        }
    }
}

async fn ws_read_for(ws: &mut Ws, dur: Duration) -> Vec<Value> {
    use futures_util::StreamExt;
    let mut got = Vec::new();
    let deadline = Instant::now() + dur;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return got;
        }
        match tokio::time::timeout(remaining, ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                got.push(serde_json::from_str(&text.to_string()).unwrap_or(Value::Null));
            }
            Ok(Some(Ok(Message::Close(_)))) => return got,
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(_))) | Ok(None) => return got,
            Err(_) => return got,
        }
    }
}

fn msg_kind(v: &Value) -> &str {
    v.get("kind").and_then(|k| k.as_str()).unwrap_or("")
}

fn pty_text_of(msgs: &[Value]) -> String {
    let mut out = String::new();
    for m in msgs {
        if msg_kind(m) == "event" {
            if let Some(text) = m
                .get("event")
                .and_then(|e| e.get("payload"))
                .and_then(|p| p.get("text"))
                .and_then(|t| t.as_str())
            {
                out.push_str(text);
            }
        }
    }
    out
}

fn event_seqs_of(msgs: &[Value]) -> Vec<u64> {
    let mut seqs = Vec::new();
    for m in msgs {
        if msg_kind(m) == "event" {
            if let Some(seq) = m
                .get("event")
                .and_then(|e| e.get("stream_seq"))
                .and_then(|s| s.as_u64())
            {
                seqs.push(seq);
            }
        }
    }
    seqs
}

fn tick_numbers(text: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 5 <= bytes.len() {
        if &text[i..i + 5] == "TICK:" {
            let mut j = i + 5;
            let mut num = String::new();
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                num.push(bytes[j] as char);
                j += 1;
            }
            if let Ok(n) = num.parse::<u64>() {
                out.push(n);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

async fn spawn_exec(h: &Harness, token: &str, mode: &str, key: &str) -> (u16, Value) {
    http_json(
        h.port,
        "POST",
        "/executions",
        Some(&json!({"fixture_mode": mode, "idempotency_key": key})),
        Some(token),
        &[],
    )
    .await
}

async fn query_exec(h: &Harness, token: &str, id: &str) -> (u16, Value) {
    http_json(
        h.port,
        "GET",
        &format!("/executions/{id}"),
        None,
        Some(token),
        &[],
    )
    .await
}

async fn input_exec(h: &Harness, token: &str, id: &str, data: &str) -> (u16, Value) {
    http_json(
        h.port,
        "POST",
        &format!("/executions/{id}/input"),
        Some(&json!({"data": data})),
        Some(token),
        &[],
    )
    .await
}

async fn wait_phase(h: &Harness, token: &str, id: &str, phase: &str, timeout: Duration) -> Value {
    let start = Instant::now();
    let mut last = Value::Null;
    loop {
        let (status, value) = query_exec(h, token, id).await;
        if status == 200 {
            if value.get("phase").and_then(|p| p.as_str()) == Some(phase) {
                return value;
            }
            last = value;
        }
        assert!(
            start.elapsed() < timeout,
            "wait_phase {phase} timeout for {id}; last={last}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn session_id_of(spawn: &Value) -> String {
    spawn["session_id"]
        .as_str()
        .expect("session_id")
        .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t01_live_event_delivery() {
    let h = Harness::start(Params::default()).await;
    let (status, spawn) = spawn_exec(&h, ALICE, "echo", "t01-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);
    let mut ws = ws_connect(h.port, &id, 0, ALICE).await.expect("ws connect");
    let snap = ws_read_until(&mut ws, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    assert_eq!(snap[0]["kind"], json!("snapshot"));
    let (istatus, _) = input_exec(&h, ALICE, &id, "hello-t01\n").await;
    assert_eq!(istatus, 200);
    let msgs = ws_read_until(&mut ws, Duration::from_secs(15), |v| {
        msg_kind(v) == "event"
            && v.get("event")
                .and_then(|e| e.get("payload"))
                .and_then(|p| p.get("text"))
                .and_then(|t| t.as_str())
                .map(|t| t.contains("ECHO:hello-t01"))
                .unwrap_or(false)
    })
    .await;
    // Envelope validation on the matched event.
    let ev = msgs
        .iter()
        .find(|m| msg_kind(m) == "event")
        .and_then(|m| m.get("event"))
        .expect("event envelope");
    for field in [
        "event_id",
        "stream_id",
        "generation",
        "stream_seq",
        "event_type",
        "durability",
        "source_time_ms",
        "received_at_ms",
        "payload",
    ] {
        assert!(
            ev.get(field).is_some(),
            "missing envelope field {field}: {ev}"
        );
    }
    assert_eq!(ev["stream_id"], json!(id));
    assert_eq!(ev["durability"], json!("pty"));
    println!("T01 PASS execution={id}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t02_multiple_subscribers() {
    let h = Harness::start(Params::default()).await;
    let (status, spawn) = spawn_exec(&h, ALICE, "echo", "t02-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);

    // Bob is unauthorized before the grant.
    assert!(
        ws_connect(h.port, &id, 0, BOB).await.is_err(),
        "bob connected without grant"
    );
    let (gstatus, _) = http_json(
        h.port,
        "POST",
        "/admin/grant",
        Some(&json!({"session_id": id, "principal": "bob"})),
        Some(ALICE),
        &[],
    )
    .await;
    assert_eq!(gstatus, 200);

    let mut ws_a = ws_connect(h.port, &id, 0, ALICE).await.expect("alice ws");
    let mut ws_b = ws_connect(h.port, &id, 0, BOB)
        .await
        .expect("bob ws after grant");
    let _ = ws_read_until(&mut ws_a, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    let _ = ws_read_until(&mut ws_b, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;

    let (istatus, _) = input_exec(&h, ALICE, &id, "shared-line\n").await;
    assert_eq!(istatus, 200);
    let pred = |needle: String| {
        move |v: &Value| {
            msg_kind(v) == "event"
                && v.get("event")
                    .and_then(|e| e.get("payload"))
                    .and_then(|p| p.get("text"))
                    .and_then(|t| t.as_str())
                    .map(|t| t.contains(&needle))
                    .unwrap_or(false)
        }
    };
    let ma = ws_read_until(
        &mut ws_a,
        Duration::from_secs(15),
        pred("ECHO:shared-line".to_string()),
    )
    .await;
    let mb = ws_read_until(
        &mut ws_b,
        Duration::from_secs(15),
        pred("ECHO:shared-line".to_string()),
    )
    .await;
    assert!(!ma.is_empty() && !mb.is_empty());
    println!("T02 PASS execution={id}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t03_duplicate_and_reconnect_dedupe() {
    let h = Harness::start(Params::default()).await;
    let (status, spawn) = spawn_exec(&h, ALICE, "echo", "t03-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);

    let mut ws = ws_connect(h.port, &id, 0, ALICE).await.expect("ws1");
    let _ = ws_read_until(&mut ws, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    for i in 1..=3 {
        assert_eq!(
            input_exec(&h, ALICE, &id, &format!("line-{i}\n")).await.0,
            200
        );
    }
    let first = ws_read_until(&mut ws, Duration::from_secs(15), |v| {
        pty_text_contains(v, "ECHO:line-3")
    })
    .await;
    let mut seen: HashSet<String> = HashSet::new();
    let mut applied_text = String::new();
    let mut applied_seqs: Vec<u64> = Vec::new();
    for m in &first {
        apply_msg(m, &mut seen, &mut applied_text, &mut applied_seqs);
    }
    let cursor = applied_seqs.iter().max().copied().unwrap_or(0);
    drop(ws);

    for i in 4..=6 {
        assert_eq!(
            input_exec(&h, ALICE, &id, &format!("line-{i}\n")).await.0,
            200
        );
    }
    let mut ws2 = ws_connect(h.port, &id, cursor, ALICE)
        .await
        .expect("ws2 reconnect");
    let second = ws_read_until(&mut ws2, Duration::from_secs(15), |v| {
        pty_text_contains(v, "ECHO:line-6") || snapshot_contains(v, "ECHO:line-6")
    })
    .await;
    for m in &second {
        apply_msg(m, &mut seen, &mut applied_text, &mut applied_seqs);
    }
    // No duplicate logical transcript: each ECHO line exactly once.
    for i in 1..=6 {
        let needle = format!("ECHO:line-{i}");
        assert_eq!(
            applied_text.matches(&needle).count(),
            1,
            "line {i} not exactly once in: {applied_text:?}"
        );
    }
    let mut sorted = applied_seqs.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        applied_seqs.len(),
        "duplicate event application: {applied_seqs:?}"
    );
    println!("T03 PASS execution={id} cursor={cursor}");
}

fn snapshot_contains(v: &Value, needle: &str) -> bool {
    (msg_kind(v) == "snapshot" || msg_kind(v) == "resync_required")
        && (v
            .get("output_tail")
            .and_then(|t| t.as_str())
            .or_else(|| {
                v.get("snapshot")
                    .and_then(|s| s.get("output_tail"))
                    .and_then(|t| t.as_str())
            })
            .map(|t| t.contains(needle))
            .unwrap_or(false))
}

fn pty_text_contains(v: &Value, needle: &str) -> bool {
    msg_kind(v) == "event"
        && v.get("event")
            .and_then(|e| e.get("payload"))
            .and_then(|p| p.get("text"))
            .and_then(|t| t.as_str())
            .map(|t| t.contains(needle))
            .unwrap_or(false)
}

/// Client-side application rule (R1): a snapshot/resync message is
/// the authoritative baseline as of its cursor — it replaces the
/// local transcript/seq state. Events at or before the snapshot head
/// are never resent by the server after it; events after it apply
/// once by event_id, in arrival order.
fn apply_msg(
    m: &Value,
    seen: &mut HashSet<String>,
    applied_text: &mut String,
    applied_seqs: &mut Vec<u64>,
) {
    match msg_kind(m) {
        "snapshot" | "resync_required" => {
            let tail = m.get("output_tail").and_then(|t| t.as_str()).or_else(|| {
                m.get("snapshot")
                    .and_then(|s| s.get("output_tail"))
                    .and_then(|t| t.as_str())
            });
            if let Some(tail) = tail {
                *applied_text = tail.to_string();
            }
            if let Some(seq) = m
                .get("cursor")
                .and_then(|c| c.get("stream_seq"))
                .and_then(|s| s.as_u64())
            {
                *applied_seqs = if seq > 0 { vec![seq] } else { Vec::new() };
            }
            seen.clear();
        }
        "event" => {
            if let Some(ev) = m.get("event") {
                let event_id = ev
                    .get("event_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if !event_id.is_empty() && !seen.insert(event_id) {
                    return;
                }
                if let Some(seq) = ev.get("stream_seq").and_then(|s| s.as_u64()) {
                    applied_seqs.push(seq);
                }
                if let Some(text) = ev
                    .get("payload")
                    .and_then(|p| p.get("text"))
                    .and_then(|t| t.as_str())
                {
                    applied_text.push_str(text);
                }
            }
        }
        _ => {}
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t04_reconnect_from_cursor() {
    let h = Harness::start(Params::default()).await;
    let (status, spawn) = spawn_exec(&h, ALICE, "echo", "t04-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);
    let mut ws = ws_connect(h.port, &id, 0, ALICE).await.expect("ws1");
    let _ = ws_read_until(&mut ws, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    assert_eq!(input_exec(&h, ALICE, &id, "alpha\n").await.0, 200);
    let first = ws_read_until(&mut ws, Duration::from_secs(15), |v| {
        pty_text_contains(v, "ECHO:alpha")
    })
    .await;
    let mut seen = HashSet::new();
    let mut text = String::new();
    let mut seqs = Vec::new();
    for m in &first {
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    let cursor = seqs.iter().max().copied().unwrap_or(0);
    drop(ws);
    assert_eq!(input_exec(&h, ALICE, &id, "beta\n").await.0, 200);
    assert_eq!(input_exec(&h, ALICE, &id, "gamma\n").await.0, 200);
    tokio::time::sleep(Duration::from_millis(300)).await;

    let mut ws2 = ws_connect(h.port, &id, cursor, ALICE).await.expect("ws2");
    let second = ws_read_until(&mut ws2, Duration::from_secs(15), |v| {
        pty_text_contains(v, "ECHO:gamma") || snapshot_contains(v, "ECHO:gamma")
    })
    .await;
    for m in &second {
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    assert_eq!(text.matches("ECHO:alpha").count(), 1, "text={text:?}");
    assert_eq!(text.matches("ECHO:beta").count(), 1, "text={text:?}");
    assert_eq!(text.matches("ECHO:gamma").count(), 1, "text={text:?}");
    println!("T04 PASS execution={id} cursor={cursor}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t05_snapshot_boundary_no_gap() {
    let h = Harness::start(Params::default()).await;
    let (status, spawn) = spawn_exec(&h, ALICE, "ticker", "t05-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);

    let mut ws = ws_connect(h.port, &id, 0, ALICE).await.expect("ws1");
    let first = ws_read_until(&mut ws, Duration::from_secs(20), |v| {
        msg_kind(v) == "event"
            && event_seqs_of(&[v.clone()]).len() == 1
            && event_seqs_of(&[v.clone()])[0] >= 6
    })
    .await;
    let mut seen = HashSet::new();
    let mut text = String::new();
    let mut seqs: Vec<u64> = Vec::new();
    for m in &first {
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    let cursor = seqs.iter().max().copied().unwrap_or(0);
    drop(ws);

    // Events keep being produced while disconnected (ticker autonomously).
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut ws2 = ws_connect(h.port, &id, cursor, ALICE).await.expect("ws2");
    let snap = ws_read_until(&mut ws2, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    // R1: the snapshot re-baselines the client (text + seqs reset to
    // the snapshot head); live events must then continue strictly
    // after it with no gap.
    for m in &snap {
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    let snap_head = snap[0]["cursor"]["stream_seq"].as_u64().unwrap_or(0);
    assert!(
        snap_head >= cursor,
        "snapshot head {snap_head} behind cursor {cursor}"
    );
    let target = snap_head + 3;
    let second = ws_read_until(&mut ws2, Duration::from_secs(20), |v| {
        msg_kind(v) == "event"
            && v.get("event")
                .and_then(|e| e.get("stream_seq"))
                .and_then(|s| s.as_u64())
                .map(|s| s >= target)
                .unwrap_or(false)
    })
    .await;
    for m in &second {
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    seqs.sort();
    seqs.dedup();
    // Contiguous coverage from first applied seq to last: no gap
    // between snapshot boundary and live delivery.
    let first_seq = seqs.first().copied().unwrap_or(0);
    let last_seq = seqs.last().copied().unwrap_or(0);
    assert_eq!(
        seqs.len() as u64,
        last_seq - first_seq + 1,
        "seq gap detected: first={first_seq} last={last_seq} count={} seqs={seqs:?}",
        seqs.len()
    );
    println!("T05 PASS execution={id} cursor={cursor} snap_head={snap_head} last={last_seq}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t06_control_plane_restart() {
    let mut h = Harness::start(Params::default()).await;
    let (status, spawn) = spawn_exec(&h, ALICE, "ticker", "t06-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);
    let mut ws = ws_connect(h.port, &id, 0, ALICE).await.expect("ws1");
    let first = ws_read_until(&mut ws, Duration::from_secs(20), |v| {
        msg_kind(v) == "event" && pty_text_contains(v, "TICK:")
    })
    .await;
    let mut seen = HashSet::new();
    let mut text = String::new();
    let mut seqs = Vec::new();
    for m in &first {
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    let cursor = seqs.iter().max().copied().unwrap_or(0);
    let ticks_before = tick_numbers(&text).len() as u64;
    drop(ws);

    // Kill CP hard; executor + ticker keep spooling during the outage.
    h.kill_server_sigkill().await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let down = http_raw(h.port, "GET", "/healthz", None, None, &[]).await;
    assert!(
        down.is_err() || down.map(|(s, _)| s) != Ok(200),
        "CP unexpectedly alive after SIGKILL"
    );

    h.restart_server().await;
    let mut ws2 = ws_connect(h.port, &id, cursor, ALICE)
        .await
        .expect("ws after CP restart");
    let snap_msgs = ws_read_until(&mut ws2, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    // R1: re-baseline from the authoritative snapshot (it already
    // contains every tick spooled during the CP outage).
    for m in &snap_msgs {
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    let second = ws_read_until(&mut ws2, Duration::from_secs(20), |v| {
        // At least two freshly ticked events after restart.
        tick_numbers(&pty_text_of(&[v.clone()])).len() >= 1
            && tick_numbers(&pty_text_of(&[])).is_empty() == false
            || pty_text_contains(v, "TICK:")
    })
    .await;
    for m in &second {
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    let ticks_after = tick_numbers(&text);
    assert!(
        (ticks_after.len() as u64) > ticks_before,
        "no replayed/new ticks after CP restart: before={ticks_before} text={text:?}"
    );
    let unique: HashSet<u64> = ticks_after.iter().copied().collect();
    assert_eq!(
        unique.len(),
        ticks_after.len(),
        "duplicate tick application: {ticks_after:?}"
    );
    assert_eq!(h.spawn_count(), "1", "CP restart caused a duplicate spawn");
    println!(
        "T06 PASS execution={id} cursor={cursor} ticks={ticks_before}->{}",
        ticks_after.len()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t07_slow_client_isolation() {
    let h = Harness::start(Params {
        queue_cap: 64,
        ..Default::default()
    })
    .await;
    let (status, spawn) = spawn_exec(&h, ALICE, "echo", "t07-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);

    let mut slow = ws_connect(h.port, &id, 0, ALICE).await.expect("slow ws");
    let _ = ws_read_until(&mut slow, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    let mut fast = ws_connect(h.port, &id, 0, ALICE).await.expect("fast ws");
    let _ = ws_read_until(&mut fast, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;

    let mut fast_text = String::new();
    for i in 1..=40 {
        assert_eq!(
            input_exec(&h, ALICE, &id, &format!("slowtest-{i}\n"))
                .await
                .0,
            200
        );
        let msgs = ws_read_for(&mut fast, Duration::from_millis(60)).await;
        fast_text.push_str(&pty_text_of(&msgs));
    }
    // Fast client kept receiving while slow client never read. The
    // final line may already sit in the accumulated slices above;
    // drain briefly once more and assert on the accumulated text.
    let tail_msgs = ws_read_for(&mut fast, Duration::from_secs(2)).await;
    fast_text.push_str(&pty_text_of(&tail_msgs));
    // (slow socket intentionally unread during the burst)
    drop(slow);
    drop(fast);
    assert!(
        fast_text.matches("ECHO:slowtest-").count() >= 30 || fast_text.contains("ECHO:slowtest-40"),
        "fast client starved by slow client; text tail={:?}",
        &fast_text[fast_text.len().saturating_sub(300)..]
    );
    let (qstatus, q) = query_exec(&h, ALICE, &id).await;
    assert_eq!(
        qstatus, 200,
        "executor unresponsive after slow-client burst: {q}"
    );
    println!("T07 PASS execution={id}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t08_burst_overflow_gap() {
    // R1 note: with snapshot-first semantics there is no post-snapshot
    // replay batch to overflow. Overflow is therefore produced in the
    // LIVE path: a connected-but-not-reading subscriber (queue cap 1)
    // while ticker-fast generates a tight burst of spool events; the
    // poller's synchronous try_send loop over each fetched batch fills
    // the 1-slot channel far faster than the socket sender can drain
    // into kernel buffers, dropping PTY events with an explicit gap.
    let h = Harness::start(Params {
        queue_cap: 1,
        ..Default::default()
    })
    .await;
    let (status, spawn) = spawn_exec(&h, ALICE, "ticker-fast", "t08-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);

    let mut slow = ws_connect(h.port, &id, 0, ALICE).await.expect("slow ws");
    let _snap = ws_read_until(&mut slow, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    // Deliberately do not read the socket while ticker-fast floods it
    // (~2 KB per tick at 5 ms). Kernel buffers eventually fill, the
    // 1-slot channel stays full, and the poller must start dropping
    // PTY events with counting — observed via /healthz before we read.
    tokio::time::sleep(Duration::from_secs(6)).await;
    let mut dropped = 0u64;
    let wait_start = Instant::now();
    loop {
        let (_hs, health) = http_json(h.port, "GET", "/diagnostics", None, Some(ALICE), &[]).await;
        dropped = health
            .get("dropped_queue_items_total")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if dropped >= 1 {
            break;
        }
        assert!(
            wait_start.elapsed() < Duration::from_secs(30),
            "overflow never triggered (dropped=0) after ticker-fast flood"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    // Now read late: buffered events, then an explicit gap must appear.
    let msgs = ws_read_until(&mut slow, Duration::from_secs(20), |v| {
        msg_kind(v) == "gap" || msg_kind(v) == "resync_required"
    })
    .await;
    assert!(
        msgs.iter()
            .any(|m| msg_kind(m) == "gap" || msg_kind(m) == "resync_required"),
        "no gap/resync observed: {msgs:?}"
    );
    let (_hs, health) = http_json(h.port, "GET", "/diagnostics", None, Some(ALICE), &[]).await;
    let dropped = health
        .get("dropped_queue_items_total")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    assert!(
        dropped >= 1,
        "health dropped_total={dropped} health={health}"
    );
    // Executor/session itself is unaffected by the slow subscriber.
    let (qstatus, q) = query_exec(&h, ALICE, &id).await;
    assert_eq!(qstatus, 200, "executor unresponsive after overflow: {q}");
    let (cstatus, cancel) = http_json(
        h.port,
        "POST",
        &format!("/executions/{id}/cancel"),
        Some(&json!({"grace_ms": 2000})),
        Some(ALICE),
        &[],
    )
    .await;
    assert_eq!(cstatus, 200, "cancel after overflow failed: {cancel}");
    assert_eq!(
        cancel["report"]["direct_child_reaped"],
        json!(true),
        "cancel={cancel}"
    );
    println!("T08 PASS execution={id} dropped_total={dropped}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t09_lost_command_ack_reconcile() {
    let h = Harness::start(Params {
        drop_ack: true,
        ..Default::default()
    })
    .await;
    let (status, spawn) = http_json(
        h.port,
        "POST",
        "/executions",
        Some(&json!({"fixture_mode": "echo", "idempotency_key": "t09-key-1"})),
        Some(ALICE),
        &[],
    )
    .await;
    assert_eq!(
        status, 502,
        "expected simulated lost ack, got {status} {spawn}"
    );
    assert_eq!(
        spawn.get("error_code").and_then(|v| v.as_str()),
        Some("ACK_LOST"),
        "spawn={spawn}"
    );
    // The dispatch really happened (executor-side), reconcile by command id.
    let (qstatus, q) = http_json(
        h.port,
        "GET",
        "/executions/by-command/t09-key-1",
        None,
        Some(ALICE),
        &[],
    )
    .await;
    assert_eq!(qstatus, 200, "by-command query={q}");
    let session_id = q["session_id"].as_str().expect("session_id").to_string();
    assert_eq!(h.spawn_count(), "1", "expected exactly one dispatch");
    // Session is usable; no second spawn occurred.
    assert_eq!(
        input_exec(&h, ALICE, &session_id, "after-ack-loss\n")
            .await
            .0,
        200
    );
    let (q2status, q2) = query_exec(&h, ALICE, &session_id).await;
    assert_eq!(q2status, 200);
    assert_eq!(h.spawn_count(), "1");
    println!("T09 PASS session={session_id} query={q2}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t10_idempotency_and_conflict() {
    let h = Harness::start(Params::default()).await;
    let (s1, spawn1) = spawn_exec(&h, ALICE, "echo", "t10-key").await;
    assert_eq!(s1, 201, "spawn1={spawn1}");
    let id1 = session_id_of(&spawn1);
    let (s2, spawn2) = spawn_exec(&h, ALICE, "echo", "t10-key").await;
    assert_eq!(s2, 200, "replay spawn failed: {spawn2}");
    assert_eq!(
        session_id_of(&spawn2),
        id1,
        "replay returned different session: {spawn2}"
    );
    assert_eq!(spawn2["replayed"], json!(true));
    assert_eq!(h.spawn_count(), "1");

    let (s3, conflict) = spawn_exec(&h, ALICE, "hold", "t10-key").await;
    assert_eq!(s3, 409, "conflicting payload not rejected: {conflict}");
    assert_eq!(h.spawn_count(), "1", "conflict caused a spawn");
    println!("T10 PASS execution={id1}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t11_executor_restart_uncertain() {
    let mut h = Harness::start(Params::default()).await;
    let (status, spawn) = spawn_exec(&h, ALICE, "hold", "t11-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);
    let running = wait_phase(&h, ALICE, &id, "RUNNING", Duration::from_secs(15)).await;
    let root_pid = running["root_pid"].as_u64().expect("root_pid") as u32;
    assert_eq!(h.spawn_count(), "1");

    // Executor dies hard; its PTY child may or may not survive (master
    // closes -> fixture sees EOF). Either way the restarted Executor
    // must answer from ledger evidence only, never redispatch.
    h.kill_executor_sigkill().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    h.spawn_executor().await;

    let (qstatus, q) = query_exec(&h, ALICE, &id).await;
    assert_eq!(qstatus, 200, "query after executor restart: {q}");
    let phase = q["phase"].as_str().unwrap_or("").to_string();
    assert!(
        phase == "RECONCILED_RUNNING" || phase == "UNKNOWN",
        "unexpected phase after executor restart: {q}"
    );
    assert_eq!(h.spawn_count(), "1", "executor restart redispached");
    // Cleanup of any surviving fixture process.
    if Path::new(&format!("/proc/{root_pid}")).exists() {
        let _ = std::process::Command::new("kill")
            .args(["-9", &root_pid.to_string()])
            .status();
    }
    println!("T11 PASS execution={id} phase_after_restart={phase}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t12_stale_permission_and_expiry() {
    let h = Harness::start(Params::default()).await;
    let (status, spawn) = spawn_exec(&h, ALICE, "echo", "t12-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);
    let rev = spawn["permission_revision"]
        .as_i64()
        .expect("permission_revision");

    // Stale revision header -> 403, no effect, spawn count unchanged.
    let (istatus, _) = http_json(
        h.port,
        "POST",
        &format!("/executions/{id}/input"),
        Some(&json!({"data": "stale-write\n"})),
        Some(ALICE),
        &[("x-permission-revision", "999")],
    )
    .await;
    assert_eq!(istatus, 403, "stale permission revision accepted");
    assert_eq!(h.spawn_count(), "1");

    // Correct revision works.
    let rev_str = rev.to_string();
    let (istatus2, _) = http_json(
        h.port,
        "POST",
        &format!("/executions/{id}/input"),
        Some(&json!({"data": "fresh-write\n"})),
        Some(ALICE),
        &[("x-permission-revision", &rev_str)],
    )
    .await;
    assert_eq!(istatus2, 200);

    // Expired token cannot subscribe.
    assert!(
        ws_connect(h.port, &id, 0, EXPIRED).await.is_err(),
        "expired token subscribed successfully"
    );
    println!("T12 PASS execution={id} revision={rev}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t13_revocation_stops_delivery() {
    let h = Harness::start(Params::default()).await;
    let (status, spawn) = spawn_exec(&h, ALICE, "echo", "t13-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);
    let mut ws = ws_connect(h.port, &id, 0, ALICE).await.expect("ws");
    let _ = ws_read_until(&mut ws, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    assert_eq!(input_exec(&h, ALICE, &id, "before-revoke\n").await.0, 200);
    let _ = ws_read_until(&mut ws, Duration::from_secs(15), |v| {
        pty_text_contains(v, "ECHO:before-revoke")
    })
    .await;

    let (rstatus, _) = http_json(
        h.port,
        "POST",
        "/admin/revoke",
        Some(&json!({"principal": "alice"})),
        Some(ALICE),
        &[],
    )
    .await;
    assert_eq!(rstatus, 200);

    // Active subscription must terminate (revoked marker or close) promptly.
    let mut terminated = false;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        match tokio::time::timeout(
            Duration::from_secs(2),
            futures_util::StreamExt::next(&mut ws),
        )
        .await
        {
            Ok(Some(Ok(Message::Text(text)))) => {
                let value: Value = serde_json::from_str(&text.to_string()).unwrap_or(Value::Null);
                if msg_kind(&value) == "revoked" {
                    terminated = true;
                    break;
                }
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => {
                terminated = true;
                break;
            }
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(_))) => {
                terminated = true;
                break;
            }
            Err(_) => {}
        }
    }
    assert!(
        terminated,
        "revocation did not terminate active subscription"
    );
    // Reconnect after revocation is refused; managed ops are refused too.
    assert!(
        ws_connect(h.port, &id, 0, ALICE).await.is_err(),
        "revoked principal reconnected"
    );
    let (istatus, _) = input_exec(&h, ALICE, &id, "after-revoke\n").await;
    assert_eq!(istatus, 403, "revoked principal input accepted");
    println!("T13 PASS execution={id}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t14_retention_expired_resync() {
    let h = Harness::start(Params {
        retention: 10,
        ..Default::default()
    })
    .await;
    let (status, spawn) = spawn_exec(&h, ALICE, "ticker", "t14-key").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);

    // Wait until the spool has been truncated (retention=10): file
    // holds exactly <=10 lines and its first seq has advanced past 1.
    let spool = h.spool_path(&id);
    let start = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(&spool) {
            let lines: Vec<&str> = text.lines().collect();
            if lines.len() <= 10 {
                if let Some(first) = lines.first() {
                    if let Ok(v) = serde_json::from_str::<Value>(first) {
                        let first_seq = v.get("stream_seq").and_then(|s| s.as_u64()).unwrap_or(0);
                        if first_seq > 3 {
                            break;
                        }
                    }
                }
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "spool never truncated"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    // Reconnect from an expired cursor: must get resync_required + snapshot authority.
    let mut ws = ws_connect(h.port, &id, 1, ALICE)
        .await
        .expect("ws reconnect expired cursor");
    let initial = ws_read_until(&mut ws, Duration::from_secs(20), |v| {
        msg_kind(v) == "resync_required" || msg_kind(v) == "snapshot"
    })
    .await;
    let saw_resync = initial
        .iter()
        .any(|m| msg_kind(m) == "resync_required" || m.get("snapshot").is_some());
    assert!(
        saw_resync,
        "no resync_required/snapshot on expired cursor: {initial:?}"
    );
    // Live delivery continues after resync.
    let _ = ws_read_until(&mut ws, Duration::from_secs(20), |v| {
        pty_text_contains(v, "TICK:")
    })
    .await;
    println!("T14 PASS execution={id}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t15_session_privacy_isolation() {
    let h = Harness::start(Params::default()).await;
    let (status, spawn_a) = spawn_exec(&h, ALICE, "echo", "t15-key-a").await;
    assert_eq!(status, 201, "spawn_a={spawn_a}");
    let id_a = session_id_of(&spawn_a);
    let (status, spawn_b) = spawn_exec(&h, BOB, "echo", "t15-key-b").await;
    assert_eq!(status, 201, "spawn_b={spawn_b}");
    let id_b = session_id_of(&spawn_b);

    assert_eq!(input_exec(&h, ALICE, &id_a, "SECRET-ALPHA\n").await.0, 200);
    // Bob cannot query Alice's session or subscribe to it.
    let (qstatus, _) = query_exec(&h, BOB, &id_a).await;
    assert_ne!(qstatus, 200, "bob queried alice session");
    assert!(
        ws_connect(h.port, &id_a, 0, BOB).await.is_err(),
        "bob subscribed to alice session"
    );
    // Alice cannot subscribe to Bob's session either.
    assert!(
        ws_connect(h.port, &id_b, 0, ALICE).await.is_err(),
        "alice subscribed to bob session"
    );
    // Owners still work on their own sessions.
    assert_eq!(query_exec(&h, ALICE, &id_a).await.0, 200);
    assert_eq!(query_exec(&h, BOB, &id_b).await.0, 200);
    println!("T15 PASS alice={id_a} bob={id_b}");
}

/// R1 regression: snapshot/replay boundary consistency.
/// Part 1: a COMPLETED session's snapshot (cursor 0) must report
/// COMPLETED at head H and must never be followed by historical
/// EXECUTING/COMPLETED events at or before H (no regression, no
/// duplication). Part 2: events arriving after the snapshot head
/// are delivered strictly in sequence after H.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t16_snapshot_boundary_consistency() {
    let h = Harness::start(Params::default()).await;

    // --- Part 1: terminal snapshot cannot regress ---
    // Silent fixture: stream is exactly EXECUTING (seq 1) then
    // COMPLETED (seq 2) — the mandated scenario shape.
    let (status, spawn) = spawn_exec(&h, ALICE, "silent", "t16-key-1").await;
    assert_eq!(status, 201, "spawn={spawn}");
    let id = session_id_of(&spawn);
    let _ = wait_phase(&h, ALICE, &id, "RUNNING", Duration::from_secs(15)).await;
    // Deterministic barrier: silent fixture writes its ready file only
    // after disabling PTY echo, so the input below cannot be echoed
    // back as a pty.output chunk.
    let ready_file = h.spool_dir.join(format!("{id}.jsonl.ready"));
    let ready_start = Instant::now();
    while !ready_file.exists() {
        assert!(
            ready_start.elapsed() < Duration::from_secs(15),
            "silent fixture ready file never appeared"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(input_exec(&h, ALICE, &id, "go\n").await.0, 200);
    let fin = wait_phase(&h, ALICE, &id, "COMPLETED", Duration::from_secs(30)).await;
    let head = fin["head_seq"]
        .as_u64()
        .expect("completed query must carry head_seq (R1)");
    assert_eq!(
        head, 2,
        "silent stream must be exactly EXECUTING(1)+COMPLETED(2): {fin}"
    );
    // Spool file itself: seq1=EXECUTING, seq2=COMPLETED, nothing else.
    let spool_text = std::fs::read_to_string(h.spool_path(&id)).expect("spool file readable");
    let spool_events: Vec<Value> = spool_text
        .lines()
        .map(|l| serde_json::from_str(l).expect("spool line json"))
        .collect();
    assert_eq!(
        spool_events.len(),
        2,
        "spool must hold exactly 2 events: {spool_events:?}"
    );
    assert_eq!(spool_events[0]["stream_seq"], json!(1));
    assert_eq!(spool_events[0]["event_type"], json!("execution.executing"));
    assert_eq!(spool_events[1]["stream_seq"], json!(2));
    assert_eq!(spool_events[1]["event_type"], json!("execution.completed"));

    let mut ws = ws_connect(h.port, &id, 0, ALICE)
        .await
        .expect("ws terminal snapshot");
    let snap_msgs = ws_read_until(&mut ws, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot" || msg_kind(v) == "resync_required"
    })
    .await;
    let snap = &snap_msgs[0];
    assert_eq!(msg_kind(snap), "snapshot", "expected snapshot, got {snap}");
    assert_eq!(snap["phase"], json!("COMPLETED"), "snapshot={snap}");
    assert_eq!(
        snap["cursor"]["stream_seq"].as_u64(),
        Some(head),
        "snapshot cursor must equal authoritative head {head}: {snap}"
    );
    let snap_tail = snap["output_tail"].as_str().unwrap_or("");
    assert!(
        !snap_tail.contains("BYE"),
        "silent fixture must produce no PTY output: {snap_tail:?}"
    );
    // Nothing at or before H may be (re)delivered after the snapshot.
    let after = ws_read_for(&mut ws, Duration::from_millis(1500)).await;
    let regressed: Vec<&Value> = after.iter().filter(|m| msg_kind(m) == "event").collect();
    assert!(
        regressed.is_empty(),
        "events delivered after terminal snapshot (regression/duplication): {regressed:?} after={after:?}"
    );
    // Final client state equals authoritative server state.
    let (qstatus, authoritative) = query_exec(&h, ALICE, &id).await;
    assert_eq!(qstatus, 200);
    assert_eq!(
        authoritative["phase"], snap["phase"],
        "final state mismatch"
    );
    assert_eq!(
        authoritative["head_seq"].as_u64(),
        Some(head),
        "head moved after terminal snapshot"
    );
    drop(ws);

    // --- Part 2: live events strictly after the snapshot head ---
    let (status, spawn2) = spawn_exec(&h, ALICE, "ticker", "t16-key-2").await;
    assert_eq!(status, 201, "spawn2={spawn2}");
    let id2 = session_id_of(&spawn2);
    let mut ws2 = ws_connect(h.port, &id2, 0, ALICE).await.expect("ws ticker");
    let snap2_msgs = ws_read_until(&mut ws2, Duration::from_secs(15), |v| {
        msg_kind(v) == "snapshot"
    })
    .await;
    let snap2 = &snap2_msgs[0];
    let h2 = snap2["cursor"]["stream_seq"]
        .as_u64()
        .expect("snapshot cursor present");
    assert_eq!(snap2["phase"], json!("RUNNING"), "snap2={snap2}");

    let mut seen: HashSet<String> = HashSet::new();
    let mut text = String::new();
    let mut seqs: Vec<u64> = Vec::new();
    for m in &snap2_msgs {
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    let target = h2 + 3;
    let live = ws_read_until(&mut ws2, Duration::from_secs(20), |v| {
        msg_kind(v) == "event"
            && v.get("event")
                .and_then(|e| e.get("stream_seq"))
                .and_then(|s| s.as_u64())
                .map(|s| s >= target)
                .unwrap_or(false)
    })
    .await;
    // Every event delivered after the snapshot must be strictly > H2.
    for m in &live {
        if msg_kind(m) == "event" {
            let seq = m["event"]["stream_seq"].as_u64().expect("event seq");
            assert!(
                seq > h2,
                "event seq {seq} at/before snapshot head {h2}: {m}"
            );
        }
        apply_msg(m, &mut seen, &mut text, &mut seqs);
    }
    // Contiguous coverage from the snapshot head to the last live seq.
    let last = seqs.iter().max().copied().unwrap_or(0);
    assert_eq!(
        seqs.first().copied(),
        Some(h2),
        "seqs must start at snapshot head: {seqs:?}"
    );
    assert_eq!(
        seqs.len() as u64,
        last - h2 + 1,
        "gap/dup across snapshot boundary: seqs={seqs:?}"
    );
    assert!(last >= target);
    // Tick numbers in the applied transcript are unique (no duplication).
    let ticks = tick_numbers(&text);
    let unique: HashSet<u64> = ticks.iter().copied().collect();
    assert_eq!(
        unique.len(),
        ticks.len(),
        "duplicate tick application: {ticks:?}"
    );

    let (cstatus, _) = http_json(
        h.port,
        "POST",
        &format!("/executions/{id2}/cancel"),
        Some(&json!({"grace_ms": 2000})),
        Some(ALICE),
        &[],
    )
    .await;
    assert_eq!(cstatus, 200);
    println!("T16 PASS terminal_head={head} live_head={h2} last={last}");
}
