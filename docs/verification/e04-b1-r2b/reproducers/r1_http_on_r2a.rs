//! AHQ-E03 integration tests: browser-mediated native OpenCode sessions.
//!
//! Real processes: SurrealDB + agent-hq-executor + agent-hq-server. The runtime is a FAKE
//! `opencode` script (deterministic, no model, no network, no cost) that behaves like
//! `opencode run --standalone --format json --auto [--model M] [--session ID] <prompt>`:
//! it prints JSON events carrying a native `sessionID`, writes the requested file, and records
//! its argv. These tests prove the Agent HQ integration (identity correlation, persistence,
//! resume with the SAME native id, no model override, cancel + process-tree cleanup, CP restart
//! without duplicate dispatch). Runtime behaviour of the REAL OpenCode is verified separately in
//! the disposable container (see the E03 report) and is never claimed from these tests.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};

static COUNTER: AtomicU64 = AtomicU64::new(1);
const OWNER_PASSWORD: &str = "correct-horse-test-pass";

fn bin_env(name: &str) -> &'static str {
    match name {
        "server" => env!("CARGO_BIN_EXE_agent-hq-server"),
        "executor" => env!("CARGO_BIN_EXE_agent-hq-executor"),
        "fixture" => env!("CARGO_BIN_EXE_poc-fixture"),
        _ => panic!("unknown bin {name}"),
    }
}

fn surreal_bin() -> String {
    std::env::var("AHQ_SURREAL_BIN")
        .or_else(|_| std::env::var("POC07_SURREAL_BIN"))
        .unwrap_or_else(|_| "/workspace/poc07run/bin/surreal".to_string())
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral")
        .local_addr()
        .expect("local addr")
        .port()
}

const FAKE_OPENCODE: &str = r#"#!/bin/bash
# Fake `opencode run --standalone --format json --auto [--model M] [--session ID] <prompt>`
echo "$@" >> "$PWD/.fake-argv.log"
sess=""; prompt=""
while [ $# -gt 0 ]; do
  case "$1" in
    --session) sess="$2"; shift 2;;
    --model|--format) shift 2;;
    run|--standalone|--auto) shift;;
    *) prompt="$1"; shift;;
  esac
done
[ -z "$sess" ] && sess="ses_fake$(date +%s%N | tail -c 9)"
printf '{"type":"step_start","sessionID":"%s","part":{"providerID":"fake","modelID":"fake-model"}}\n' "$sess"
if [[ "$prompt" == *ESCAPE* ]]; then
  # R2A F9 fixture: a descendant that leaves the session (setsid) while its parent stays alive.
  printf '{"type":"text","sessionID":"%s","part":{"text":"holding"}}\n' "$sess"
  echo $$ > "$PWD/hold.pid"
  setsid sleep 300 >/dev/null 2>&1 </dev/null &
  echo $! > "$PWD/escape.pid"
  sleep 120 &
  echo $! > "$PWD/hold-sleep.pid"
  wait
  exit 0
fi
if [[ "$prompt" == *HOLD* ]]; then
  printf '{"type":"text","sessionID":"%s","part":{"text":"holding"}}\n' "$sess"
  echo $$ > "$PWD/hold.pid"
  sleep 120 &
  echo $! > "$PWD/hold-sleep.pid"
  wait
  exit 0
fi
file=$(echo "$prompt" | sed -n 's/^Create \([A-Za-z0-9_.]*\) containing exactly \([A-Za-z0-9_]*\)\..*/\1/p')
text=$(echo "$prompt" | sed -n 's/^Create \([A-Za-z0-9_.]*\) containing exactly \([A-Za-z0-9_]*\)\..*/\2/p')
if [ -n "$file" ]; then printf '%s' "$text" > "$file"; fi
printf '{"type":"text","sessionID":"%s","part":{"text":"done %s"}}\n' "$sess" "$file"
printf '{"type":"step_finish","sessionID":"%s","part":{"reason":"stop"}}\n' "$sess"
exit 0
"#;

const FAKE_OC_SERVER: &str = r#"#!/usr/bin/env python3
# Fake official `opencode serve --hostname H --port P` (deterministic, no model, no network).
import base64, json, os, secrets, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
port = int(sys.argv[sys.argv.index('--port') + 1])
pw = 'fakepw' + secrets.token_hex(6)
AUTH = 'Basic ' + base64.b64encode(('opencode:' + pw).encode()).decode()
STATE = os.path.join(os.getcwd(), '.fake-oc-state.json')
LOG = os.path.join(os.getcwd(), '.fake-oc.log')
open(os.path.join(os.getcwd(), 'fake-server.pid'), 'w').write(str(os.getpid()))
lock = threading.Lock()
subs = []
pending = {}
interrupted = set()
seqs = {}
def log(line):
    with open(LOG, 'a') as f: f.write(line + '\n')
log('argv ' + ' '.join(sys.argv[1:]))
def load():
    try: return json.load(open(STATE))
    except Exception: return {}
def save(d): json.dump(d, open(STATE, 'w'))
def emit(sid, typ, data=None, durable=True):
    seqs[sid] = seqs.get(sid, 0) + 1
    ev = {'id': 'evt_%d' % time.time_ns(), 'created': int(time.time() * 1000), 'type': typ,
          'data': dict({'sessionID': sid}, **(data or {}))}
    if durable: ev['durable'] = {'aggregateID': sid, 'seq': seqs[sid], 'version': 1}
    with lock:
        for q in subs: q.append(ev)
def run(sid, prompt):
    d = load()
    d[sid]['time'] = {'created': d[sid]['time']['created'], 'busy': int(time.time() * 1000)}
    save(d)
    emit(sid, 'session.execution.started')
    import re
    m = re.search(r'Create ([A-Za-z0-9_.]+) containing exactly ([A-Za-z0-9_]+)\.', prompt)
    if 'HOLD' in prompt:
        emit(sid, 'session.text.delta', {'delta': 'holding'})
        for _ in range(1200):
            if sid in interrupted: break
            time.sleep(0.1)
        return
    if 'ASK' in prompt and m:
        rid = 'per_' + secrets.token_hex(6)
        req = {'id': rid, 'sessionID': sid, 'action': 'edit', 'resources': [m.group(1)], 'save': ['*'], 'metadata': {}}
        pending[rid] = {'req': req, 'decision': None}
        emit(sid, 'permission.asked', req)
        for _ in range(1200):
            if pending[rid]['decision'] or sid in interrupted: break
            time.sleep(0.05)
        if sid in interrupted: return
        decision = pending.pop(rid)['decision']
        emit(sid, 'permission.replied', {'requestID': rid, 'reply': decision})
        if decision == 'reject':
            emit(sid, 'session.execution.failed', {'reason': 'permission rejected'})
            return
    if m:
        open(os.path.join(os.getcwd(), m.group(1)), 'w').write(m.group(2))
        emit(sid, 'session.tool.called', {'id': 't1', 'input': {'path': m.group(1), 'content': m.group(2)}})
        emit(sid, 'session.tool.success', {'id': 't1', 'content': [{'type': 'text', 'text': 'Created file successfully: ' + m.group(1)}]})
    emit(sid, 'session.text.delta', {'delta': 'done ' + (m.group(1) if m else '')})
    emit(sid, 'session.step.ended', {'finish': 'stop', 'tokens': {'input': 1, 'output': 1}, 'cost': 0})
    emit(sid, 'session.usage.updated', {'cost': 0, 'tokens': {'input': 1, 'output': 1}}, durable=False)
    d = load(); d[sid]['time']['idle'] = int(time.time() * 1000); d[sid]['outcome'] = 'succeeded'; save(d)
    emit(sid, 'session.execution.succeeded')
class H(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.0'
    def log_message(self, *a): pass
    def ok(self): return self.headers.get('Authorization') == AUTH
    def send(self, code, obj=None):
        body = b'' if obj is None else json.dumps(obj).encode()
        self.send_response(code); self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body)
    def body(self):
        n = int(self.headers.get('Content-Length') or 0)
        return json.loads(self.rfile.read(n) or b'{}') if n else {}
    def do_GET(self):
        if not self.ok(): return self.send(401, {'_tag': 'UnauthorizedError'})
        p = self.path
        if p == '/api/info': return self.send(200, {'version': 'fake'})
        if p == '/api/event':
            q = []
            with lock: subs.append(q)
            self.send_response(200); self.send_header('Content-Type', 'text/event-stream'); self.end_headers()
            self.wfile.write(b'data: ' + json.dumps({'type': 'server.connected', 'data': {}}).encode() + b'\n\n'); self.wfile.flush()
            try:
                while True:
                    while q:
                        self.wfile.write(b'data: ' + json.dumps(q.pop(0)).encode() + b'\n\n'); self.wfile.flush()
                    time.sleep(0.05)
            except Exception: return
        parts = p.split('/')
        if len(parts) >= 4 and parts[2] == 'session':
            sid = parts[3]; d = load()
            if sid not in d: return self.send(404, {'_tag': 'SessionNotFoundError'})
            if len(parts) == 4: return self.send(200, {'data': dict(d[sid], id=sid)})
            if parts[4] == 'message':
                return self.send(200, {'data': [{'type': 'idle'}, {'type': 'assistant', 'model': {'id': 'fake-model', 'providerID': 'fake'}}]})
            if parts[4] == 'permission': return self.send(200, {'data': [v['req'] for v in pending.values() if v['req']['sessionID'] == sid]})
        self.send(404, {})
    def do_POST(self):
        if not self.ok(): return self.send(401, {'_tag': 'UnauthorizedError'})
        parts = self.path.split('/'); b = self.body()
        if self.path == '/api/session':
            sid = 'ses_fake' + secrets.token_hex(5); d = load()
            d[sid] = {'time': {'created': int(time.time() * 1000)}, 'location': b.get('location')}; save(d)
            log('create ' + json.dumps(b)); return self.send(200, {'data': {'id': sid}})
        if len(parts) >= 5 and parts[2] == 'session':
            sid = parts[3]; d = load()
            if sid not in d: return self.send(404, {})
            if parts[4] == 'prompt':
                log('prompt ' + sid + ' ' + b.get('text', ''))
                threading.Thread(target=run, args=(sid, b.get('text', '')), daemon=True).start()
                return self.send(200, {'data': {'id': 'msg_1', 'sessionID': sid}})
            if parts[4] == 'interrupt':
                log('interrupt ' + sid); interrupted.add(sid); emit(sid, 'session.execution.interrupted', {'reason': 'user'})
                return self.send(200, {'interrupted': True})
            if parts[4] == 'permission' and len(parts) == 7 and parts[6] == 'reply':
                rid = parts[5]
                if rid not in pending: return self.send(404, {'_tag': 'PermissionNotFoundError'})
                log('reply ' + rid + ' ' + b.get('decision', '')); pending[rid]['decision'] = b.get('decision')
                self.send_response(204); self.send_header('Content-Length', '0'); self.end_headers(); return
        self.send(404, {})
print('server password ' + pw, flush=True)
ThreadingHTTPServer(('127.0.0.1', port), H).serve_forever()
"#;

struct Harness {
    dir: PathBuf,
    ipc_dir: PathBuf,
    state_dir: PathBuf,
    spool_dir: PathBuf,
    workspace_root: PathBuf,
    identity_file: PathBuf,
    spawn_count_file: PathBuf,
    transport: &'static str,
    port: u16,
    surreal_port: u16,
    surreal: Option<Child>,
    executor: Option<Child>,
    server: Option<Child>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        for c in [
            self.server.take(),
            self.executor.take(),
            self.surreal.take(),
        ]
        .into_iter()
        .flatten()
        {
            let mut c = c;
            let _ = c.start_kill();
        }
        // stray fake runtimes (HOLD) from this harness
        for name in ["hold-sleep.pid", "hold.pid", "escape.pid"] {
            if let Ok(entries) = std::fs::read_dir(&self.workspace_root) {
                for e in entries.flatten() {
                    if let Ok(pid) = std::fs::read_to_string(e.path().join(name)) {
                        if let Ok(pid) = pid.trim().parse::<i32>() {
                            unsafe { libc::kill(pid, libc::SIGKILL) };
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Harness {
    async fn start() -> Self {
        Self::start_with("cli").await
    }

    async fn start_with(transport: &'static str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("e03-sessions-{}-{n}", std::process::id()));
        let ipc_dir = dir.join("ipc");
        let state_dir = dir.join("state");
        let spool_dir = state_dir.join("spool");
        let workspace_root = dir.join("wsroot");
        std::fs::create_dir_all(&ipc_dir).expect("ipc");
        std::fs::create_dir_all(&spool_dir).expect("spool");
        std::fs::create_dir_all(workspace_root.join("e03-ws")).expect("ws");
        std::fs::create_dir_all(workspace_root.join("other-ws")).expect("ws2");
        let fake = dir.join("fake-opencode.sh");
        std::fs::write(&fake, FAKE_OPENCODE).expect("fake");
        let fake_srv = dir.join("fake-oc-server.py");
        std::fs::write(&fake_srv, FAKE_OC_SERVER).expect("fake server");
        {
            use std::os::unix::fs::PermissionsExt;
            for f in [&fake, &fake_srv] {
                std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).expect("chmod");
            }
        }
        let surreal_port = free_port();
        let slog = std::fs::File::create(dir.join("surreal.log")).expect("log");
        let serr = slog.try_clone().expect("clone");
        let mut surreal = Command::new(surreal_bin())
            .args([
                "start",
                "--user",
                "root",
                "--pass",
                "e03-synthetic-pass",
                "--bind",
                &format!("127.0.0.1:{surreal_port}"),
                &format!("surrealkv://{}", state_dir.join("surreal-data").display()),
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
                panic!("surreal exited");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let mut h = Harness {
            dir: dir.clone(),
            ipc_dir,
            state_dir: state_dir.clone(),
            spool_dir,
            workspace_root,
            identity_file: state_dir.join("cp.identity"),
            spawn_count_file: state_dir.join("spawn-count.txt"),
            transport,
            port: 0,
            surreal_port,
            surreal: Some(surreal),
            executor: None,
            server: None,
        };
        // Server first: it writes the identity pin the Executor verifies.
        h.spawn_server().await;
        h.spawn_executor().await;
        h
    }

    async fn spawn_executor(&mut self) {
        let ready = self.dir.join("executor.ready");
        let _ = std::fs::remove_file(&ready);
        let log = std::fs::File::create(self.dir.join("executor.log")).expect("log");
        let err = log.try_clone().expect("clone");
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
            .env("AHQ_OPENCODE_TRANSPORT", self.transport)
            .env(
                "POC03_OPENCODE_BIN",
                self.dir.join(if self.transport == "server" {
                    "fake-oc-server.py"
                } else {
                    "fake-opencode.sh"
                }),
            )
            .env("POC03_WORKSPACE_ROOT", &self.workspace_root)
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
        let log = std::fs::File::create(self.dir.join(format!("server-{port}.log"))).expect("log");
        let err = log.try_clone().expect("clone");
        let mut child = Command::new(bin_env("server"))
            .env("POC01_HTTP_PORT", port.to_string())
            .env("POC01_SOCKET_DIR", &self.ipc_dir)
            .env("POC01_CP_IDENTITY_FILE", &self.identity_file)
            .env(
                "AHQ_SURREAL_URL",
                format!("ws://127.0.0.1:{}", self.surreal_port),
            )
            .env("AHQ_SURREAL_NS", "e03ns")
            .env("AHQ_SURREAL_DB", "e03")
            .env("AHQ_SURREAL_USER", "root")
            .env("AHQ_SURREAL_PASS", "e03-synthetic-pass")
            .env("AHQ_WORKSPACE_ROOT", &self.workspace_root)
            .env("AHQ_INITIAL_OWNER_PASSWORD", OWNER_PASSWORD)
            .env("AHQ_INITIAL_OWNER_PRINCIPAL", "owner")
            .stdout(std::process::Stdio::from(log))
            .stderr(std::process::Stdio::from(err))
            .spawn()
            .expect("spawn server");
        let t0 = Instant::now();
        loop {
            if raw(port, "GET", "/healthz", None, &[]).await.map(|r| r.0) == Ok(200) {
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

    async fn restart_server_sigkill(&mut self) {
        if let Some(mut child) = self.server.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.spawn_server().await;
    }

    fn spawn_count(&self) -> u64 {
        std::fs::read_to_string(&self.spawn_count_file)
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }

    /// Browser-equivalent request: cookie + CSRF header + Origin == Host.
    async fn call(
        &self,
        cookie: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> (u16, Value) {
        let host = format!("127.0.0.1:{}", self.port);
        let headers = vec![
            ("cookie".to_string(), format!("ahq_session={cookie}")),
            ("x-ahq-csrf".to_string(), "1".to_string()),
            ("host".to_string(), host.clone()),
            ("origin".to_string(), format!("http://{host}")),
        ];
        let (s, _, text) = raw(self.port, method, path, body, &headers)
            .await
            .unwrap_or_else(|e| panic!("http {method} {path}: {e}"));
        let v = serde_json::from_str(&text).unwrap_or(Value::Null);
        (s, v)
    }

    async fn login(&self) -> String {
        let (s, head, text) = raw(
            self.port,
            "POST",
            "/auth/login",
            Some(&json!({"principal": "owner", "password": OWNER_PASSWORD})),
            &[],
        )
        .await
        .expect("login");
        assert_eq!(s, 200, "login: {text}");
        for line in head.lines() {
            let lower = line.to_lowercase();
            if let Some(pos) = lower.find("ahq_session=") {
                return line[pos + "ahq_session=".len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
            }
        }
        panic!("no cookie");
    }

    async fn register_workspace(&self, cookie: &str, name: &str) -> String {
        let (s, v) = self
            .call(cookie, "POST", "/workspaces", Some(&json!({"name": name})))
            .await;
        assert_eq!(s, 201, "register {name}: {v}");
        v["id"].as_str().expect("workspace id").to_string()
    }

    async fn wait_session(&self, cookie: &str, sid: &str, want: &str, secs: u64) -> Value {
        let t0 = Instant::now();
        loop {
            let (s, v) = self
                .call(cookie, "GET", &format!("/sessions/{sid}"), None)
                .await;
            assert_eq!(s, 200, "get session: {v}");
            if v["status"] == json!(want) {
                return v;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(secs),
                "timeout waiting for status {want}; last={v}"
            );
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

async fn raw(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&Value>,
    headers: &[(String, String)],
) -> Result<(u16, String, String), String> {
    let body_str = body.map(|v| v.to_string()).unwrap_or_default();
    let has_host = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host"));
    let mut request = format!("{method} {path} HTTP/1.1\r\n");
    if !has_host {
        request.push_str("Host: localhost\r\n");
    }
    for (k, v) in headers {
        request.push_str(&format!("{k}: {v}\r\n"));
    }
    request.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
        body_str.len()
    ));
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|e| e.to_string())?;
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), stream.read_to_end(&mut buf))
        .await
        .map_err(|_| "http timeout".to_string())?
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf).to_string();
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("malformed: {text}"))?;
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("bad status: {head}"))?;
    let body_text = if head.to_lowercase().contains("transfer-encoding: chunked") {
        dechunk(rest)
    } else {
        rest.to_string()
    };
    Ok((status, head.to_string(), body_text))
}

fn dechunk(rest: &str) -> String {
    let mut out = String::new();
    let mut r = rest;
    loop {
        let Some(nl) = r.find("\r\n") else { return out };
        let Ok(size) = usize::from_str_radix(r[..nl].trim(), 16) else {
            return out;
        };
        if size == 0 {
            return out;
        }
        let start = nl + 2;
        let end = (start + size).min(r.len());
        out.push_str(&r[start..end]);
        r = &r[end..];
        if let Some(s) = r.strip_prefix("\r\n") {
            r = s;
        }
    }
}

fn pid_alive(pid: i32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
        && std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .map(|s| !s.contains(") Z "))
            .unwrap_or(false)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e03_first_session_followup_same_native_session() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;

    // Browser-supplied paths / models / native ids are refused on the raw execution route.
    let (s, v) = h
        .call(&cookie, "POST", "/executions", Some(&json!({
            "fixture_mode": "opencode", "idempotency_key": "raw-1", "prompt": "x", "workdir": "e03-ws"
        })))
        .await;
    assert_eq!(s, 403, "{v}");
    assert_eq!(v["error_code"], json!("USE_SESSIONS_API"));

    // Unknown workspace id is not a path: 404, nothing dispatched.
    let (s, v) = h
        .call(
            &cookie,
            "POST",
            "/sessions",
            Some(&json!({
                "workspace_id": "../../etc", "prompt": "x", "client_request_id": "req-unknown-ws-1"
            })),
        )
        .await;
    assert_eq!(s, 404, "{v}");
    assert_eq!(h.spawn_count(), 0);

    // Scenario A: first native session.
    let prompt1 = "Create E03_NATIVE_PROOF.txt containing exactly AGENT_HQ_E03_NATIVE_EXECUTION_OK. Do not modify any other file.";
    let (s, created) = h
        .call(
            &cookie,
            "POST",
            "/sessions",
            Some(&json!({
                "workspace_id": wid, "prompt": prompt1, "client_request_id": "req-first-0001"
            })),
        )
        .await;
    assert_eq!(s, 201, "create: {created}");
    let sid = created["id"].as_str().expect("sid").to_string();
    assert!(sid.starts_with("ses-"));
    // Not COMPLETED from the ACK alone:
    assert_ne!(created["status"], json!("completed"));

    let done = h.wait_session(&cookie, &sid, "completed", 30).await;
    let attempt1 = &done["attempts"][0];
    let native = done["native_session_id"]
        .as_str()
        .expect("native id observed")
        .to_string();
    assert!(
        native.starts_with("ses_fake"),
        "native id comes from the runtime events: {native}"
    );
    assert_eq!(attempt1["native_session_id"], json!(native));
    assert_eq!(
        done["model"],
        json!("fake/fake-model"),
        "model only from runtime events"
    );
    assert!(
        attempt1["output"].as_str().unwrap().contains(&native),
        "transcript persisted"
    );
    assert_eq!(attempt1["terminal"], json!(true));
    assert_ne!(attempt1["executor_session_id"], Value::Null);
    assert_ne!(
        sid, native,
        "Agent HQ session id and native id are distinct identities"
    );
    let proof = std::fs::read_to_string(h.workspace_root.join("e03-ws/E03_NATIVE_PROOF.txt"))
        .expect("proof file");
    assert_eq!(proof, "AGENT_HQ_E03_NATIVE_EXECUTION_OK");
    let argv1 = std::fs::read_to_string(h.workspace_root.join("e03-ws/.fake-argv.log")).unwrap();
    assert!(!argv1.contains("--model"), "no model override: {argv1}");
    assert!(
        !argv1.contains("--session"),
        "first run must not carry a native id: {argv1}"
    );
    assert_eq!(h.spawn_count(), 1);
    // E03.07: work context + filesystem evidence are persisted; completion is not acceptance.
    assert_eq!(done["work_context"]["objective"], json!(prompt1));
    assert_eq!(done["work_context"]["task_revision"], json!(1));
    assert_eq!(
        done["work_context"]["agent_profile"]["principal"],
        json!("owner")
    );
    assert_eq!(done["work_context"]["workspace"]["name"], json!("e03-ws"));
    assert_eq!(done["acceptance"]["status"], json!("NOT_ASSESSED"));
    let ev = &attempt1["evidence"];
    assert_eq!(ev["added"].as_array().unwrap().len(), 1, "{ev}");
    assert_eq!(ev["added"][0]["path"], json!("E03_NATIVE_PROOF.txt"));
    assert_eq!(
        ev["added"][0]["sha256"],
        json!("ca102f5b299f89b299dadb900966af9813c61d4aa33c777f76267b832696ac30")
    );
    assert!(
        ev["modified"].as_array().unwrap().is_empty()
            && ev["removed"].as_array().unwrap().is_empty()
    );

    // Idempotent replay: same client_request_id => same session, no new spawn.
    let (s, replay) = h
        .call(
            &cookie,
            "POST",
            "/sessions",
            Some(&json!({
                "workspace_id": wid, "prompt": prompt1, "client_request_id": "req-first-0001"
            })),
        )
        .await;
    assert_eq!(s, 200, "{replay}");
    assert_eq!(replay["id"], json!(sid));
    assert_eq!(replay["replayed"], json!(true));
    assert_eq!(h.spawn_count(), 1, "replay must not dispatch again");
    // Same request id with a different prompt is a conflict, not a silent reuse.
    let (s, _) = h
        .call(
            &cookie,
            "POST",
            "/sessions",
            Some(&json!({
                "workspace_id": wid, "prompt": "different", "client_request_id": "req-first-0001"
            })),
        )
        .await;
    assert_eq!(s, 409);

    // Scenario C: follow-up on the SAME logical session resumes the SAME native session.
    let prompt2 = "Create E03_FOLLOWUP_PROOF.txt containing exactly AGENT_HQ_E03_FOLLOWUP_OK. Do not modify any other file.";
    let (s, fu) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/messages"),
            Some(&json!({
                "prompt": prompt2, "client_request_id": "req-follow-0002"
            })),
        )
        .await;
    assert_eq!(s, 201, "follow-up: {fu}");
    let done2 = h.wait_session(&cookie, &sid, "completed", 30).await;
    assert_eq!(done2["id"], json!(sid));
    assert_eq!(
        done2["native_session_id"],
        json!(native),
        "native session id must not change"
    );
    assert_eq!(done2["attempts"].as_array().unwrap().len(), 2);
    assert_eq!(done2["attempts"][1]["native_session_id"], json!(native));
    assert_ne!(
        done2["attempts"][0]["executor_session_id"], done2["attempts"][1]["executor_session_id"],
        "each attempt is its own execution"
    );
    let argv = std::fs::read_to_string(h.workspace_root.join("e03-ws/.fake-argv.log")).unwrap();
    let lines: Vec<&str> = argv.lines().collect();
    assert_eq!(lines.len(), 2, "exactly two runtime invocations: {argv}");
    assert!(
        lines[1].contains(&format!("--session {native}")),
        "resume uses the verified id: {}",
        lines[1]
    );
    assert!(!lines[1].contains("--model"));
    assert_eq!(
        std::fs::read_to_string(h.workspace_root.join("e03-ws/E03_FOLLOWUP_PROOF.txt")).unwrap(),
        "AGENT_HQ_E03_FOLLOWUP_OK"
    );
    assert_eq!(
        std::fs::read_to_string(h.workspace_root.join("e03-ws/E03_NATIVE_PROOF.txt")).unwrap(),
        "AGENT_HQ_E03_NATIVE_EXECUTION_OK",
        "first file untouched"
    );
    assert_eq!(h.spawn_count(), 2);

    // Persistence survives a CP restart (SurrealDB): same ids, same transcript, no spawn.
    let mut h = h;
    h.restart_server_sigkill().await;
    let (s, after) = h
        .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(s, 200, "{after}");
    assert_eq!(after["native_session_id"], json!(native));
    assert_eq!(after["attempts"].as_array().unwrap().len(), 2);
    assert_eq!(
        after["attempts"][0]["output"],
        done["attempts"][0]["output"]
    );
    assert_eq!(h.spawn_count(), 2);
    let (s, list) = h.call(&cookie, "GET", "/sessions", None).await;
    assert_eq!(s, 200);
    assert_eq!(list["sessions"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e03_cancel_cleans_process_tree_and_refuses_resume_state_abuse() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (s, created) = h
        .call(&cookie, "POST", "/sessions", Some(&json!({
            "workspace_id": wid, "prompt": "HOLD this run until cancelled", "client_request_id": "req-hold-0001"
        })))
        .await;
    assert_eq!(s, 201, "{created}");
    let sid = created["id"].as_str().unwrap().to_string();
    let running = h.wait_session(&cookie, &sid, "running", 20).await;
    // LIVE-equivalent evidence: the Executor reports RUNNING for a live process.
    assert_eq!(running["attempts"][0]["phase"], json!("RUNNING"));
    // wait for the native id to appear in the runtime's own events
    let t0 = Instant::now();
    let native = loop {
        let (_, v) = h
            .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        if let Some(n) = v["native_session_id"].as_str() {
            break n.to_string();
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "native id never observed: {v}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    assert!(native.starts_with("ses_fake"));

    // Follow-up while running is refused (no second dispatch).
    let (s, v) = h
        .call(&cookie, "POST", &format!("/sessions/{sid}/messages"), Some(&json!({
            "prompt": "Create X.txt containing exactly X_OK.", "client_request_id": "req-follow-busy"
        })))
        .await;
    assert_eq!(s, 409, "{v}");
    assert_eq!(v["error_code"], json!("ATTEMPT_RUNNING"));
    assert_eq!(h.spawn_count(), 1);

    let hold_pid: i32 = std::fs::read_to_string(h.workspace_root.join("e03-ws/hold.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let sleep_pid: i32 = std::fs::read_to_string(h.workspace_root.join("e03-ws/hold-sleep.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        pid_alive(hold_pid) && pid_alive(sleep_pid),
        "runtime tree is alive before cancel"
    );

    let (s, cancelled) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/cancel"),
            Some(&json!({})),
        )
        .await;
    assert_eq!(s, 200, "{cancelled}");
    assert_eq!(cancelled["status"], json!("cancelled"));
    let report = &cancelled["attempts"][0]["report"];
    assert_eq!(
        report["status"],
        json!("VerifiedCleanWithinSession"),
        "{report}"
    );
    assert_eq!(report["session_empty"], json!(true));
    assert_eq!(report["direct_child_reaped"], json!(true));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!pid_alive(hold_pid), "runtime root process is gone");
    assert!(!pid_alive(sleep_pid), "descendant is gone (no orphan)");

    // Cancelling again is refused (nothing running), the cancelled session may be resumed.
    let (s, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/cancel"),
            Some(&json!({})),
        )
        .await;
    assert_eq!(s, 409, "{v}");
    let (s, fu) = h
        .call(&cookie, "POST", &format!("/sessions/{sid}/messages"), Some(&json!({
            "prompt": "Create AFTER_CANCEL.txt containing exactly AFTER_CANCEL_OK.", "client_request_id": "req-follow-after"
        })))
        .await;
    assert_eq!(s, 201, "{fu}");
    let done = h.wait_session(&cookie, &sid, "completed", 30).await;
    assert_eq!(done["native_session_id"], json!(native));
    let argv = std::fs::read_to_string(h.workspace_root.join("e03-ws/.fake-argv.log")).unwrap();
    assert!(argv
        .lines()
        .last()
        .unwrap()
        .contains(&format!("--session {native}")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e03_cp_restart_with_live_executor_session_reconciles_without_duplicate_spawn() {
    let mut h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (s, created) = h
        .call(&cookie, "POST", "/sessions", Some(&json!({
            "workspace_id": wid, "prompt": "HOLD across a control-plane restart", "client_request_id": "req-restart-01"
        })))
        .await;
    assert_eq!(s, 201, "{created}");
    let sid = created["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "running", 20).await;
    let exec_sid = {
        let (_, v) = h
            .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        v["attempts"][0]["executor_session_id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(h.spawn_count(), 1);
    let hold_pid: i32 = std::fs::read_to_string(h.workspace_root.join("e03-ws/hold.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    // Control Plane dies hard while the Executor still owns the live session.
    h.restart_server_sigkill().await;

    // The recovered CP reports the session from evidence, not from memory: still running.
    let (s, after) = h
        .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(s, 200, "{after}");
    assert_eq!(after["status"], json!("running"));
    assert_eq!(after["attempts"][0]["executor_session_id"], json!(exec_sid));
    assert!(pid_alive(hold_pid), "the runtime survived the CP restart");

    // Client retries the original create (lost response): no duplicate dispatch.
    let (s, replay) = h
        .call(&cookie, "POST", "/sessions", Some(&json!({
            "workspace_id": wid, "prompt": "HOLD across a control-plane restart", "client_request_id": "req-restart-01"
        })))
        .await;
    assert_eq!(s, 200, "{replay}");
    assert_eq!(replay["id"], json!(sid));
    assert_eq!(
        h.spawn_count(),
        1,
        "CP restart + retry must not spawn again"
    );
    let argv = std::fs::read_to_string(h.workspace_root.join("e03-ws/.fake-argv.log")).unwrap();
    assert_eq!(argv.lines().count(), 1, "runtime was invoked exactly once");

    // Control still works after recovery: cancel through the Executor.
    let (s, cancelled) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/cancel"),
            Some(&json!({})),
        )
        .await;
    assert_eq!(s, 200, "{cancelled}");
    assert_eq!(cancelled["status"], json!("cancelled"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!pid_alive(hold_pid));
}

// ---------------------------------------------------------------------------------------------
// E03.02–E03.05 — official server API transport (fake `opencode serve`, no model, no network).
// ---------------------------------------------------------------------------------------------

fn oc_log(h: &Harness) -> String {
    std::fs::read_to_string(h.workspace_root.join("e03-ws/.fake-oc.log")).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e03_server_transport_session_followup_same_native_session_and_policy() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;

    // Rules say "ask" for edit; the policy is exercised in the permission test, so use a
    // runtime-side bypass here: the fake only asks when the prompt contains ASK.
    let prompt1 = "Create E03_NATIVE_PROOF.txt containing exactly AGENT_HQ_E03_NATIVE_EXECUTION_OK. Do not modify any other file.";
    let (s, created) = h
        .call(
            &cookie,
            "POST",
            "/sessions",
            Some(&json!({
                "workspace_id": wid, "prompt": prompt1, "client_request_id": "req-srv-first-1",
                "task": {"scope": "Only create the proof file", "acceptance": "File holds the exact text"}
            })),
        )
        .await;
    assert_eq!(s, 201, "create: {created}");
    let sid = created["id"].as_str().unwrap().to_string();
    assert_ne!(
        created["status"],
        json!("completed"),
        "ACK is not completion"
    );

    let done = h.wait_session(&cookie, &sid, "completed", 40).await;
    let native = done["native_session_id"]
        .as_str()
        .expect("native id from the server API")
        .to_string();
    assert!(native.starts_with("ses_fake"), "{native}");
    assert_eq!(
        done["model"],
        json!("fake/fake-model"),
        "model only from the runtime message list"
    );
    let out = done["attempts"][0]["output"].as_str().unwrap();
    assert!(
        out.contains("session.text.delta") && out.contains("session.execution.succeeded"),
        "native events assembled: {out}"
    );
    assert!(
        !out.contains("server password") && !out.contains("fakepw"),
        "server password never reaches the transcript"
    );
    assert_eq!(
        std::fs::read_to_string(h.workspace_root.join("e03-ws/E03_NATIVE_PROOF.txt")).unwrap(),
        "AGENT_HQ_E03_NATIVE_EXECUTION_OK"
    );
    let log = oc_log(&h);
    assert!(
        log.contains("argv serve --hostname 127.0.0.1 --port"),
        "official serve, loopback: {log}"
    );
    assert!(
        !log.contains("--model") && !log.contains("--auto"),
        "no model override, no auto-approve: {log}"
    );
    let create_line = log
        .lines()
        .find(|l| l.starts_with("create "))
        .expect("session created through the API");
    let body: Value = serde_json::from_str(&create_line["create ".len()..]).unwrap();
    assert_eq!(
        body["location"]["directory"].as_str().unwrap(),
        h.workspace_root.join("e03-ws").to_str().unwrap()
    );
    assert!(body.get("model").is_none(), "no model in session creation");
    assert!(
        body["permissions"]
            .to_string()
            .contains("\"effect\":\"ask\""),
        "HQ permission policy handed to the runtime: {body}"
    );
    assert_eq!(h.spawn_count(), 1);
    assert_eq!(
        done["work_context"]["scope"],
        json!("Only create the proof file")
    );
    assert_eq!(
        done["work_context"]["acceptance"],
        json!("File holds the exact text")
    );
    assert_eq!(
        done["attempts"][0]["evidence"]["added"][0]["path"],
        json!("E03_NATIVE_PROOF.txt")
    );

    // Follow-up: a NEW server process, the SAME native session (resolved through the API).
    let (s, fu) = h
        .call(&cookie, "POST", &format!("/sessions/{sid}/messages"), Some(&json!({
            "prompt": "Create E03_FOLLOWUP_PROOF.txt containing exactly AGENT_HQ_E03_FOLLOWUP_OK. Do not modify any other file.",
            "client_request_id": "req-srv-follow-2"
        })))
        .await;
    assert_eq!(s, 201, "{fu}");
    let done2 = h.wait_session(&cookie, &sid, "completed", 40).await;
    assert_eq!(done2["native_session_id"], json!(native));
    assert_eq!(done2["attempts"].as_array().unwrap().len(), 2);
    let log = oc_log(&h);
    assert_eq!(
        log.lines().filter(|l| l.starts_with("create ")).count(),
        1,
        "resume must not create a new native session: {log}"
    );
    assert_eq!(log.lines().filter(|l| l.starts_with("prompt ")).count(), 2);
    assert!(log
        .lines()
        .filter(|l| l.starts_with("prompt "))
        .all(|l| l.contains(&native)));
    assert_eq!(h.spawn_count(), 2);
    // The server is torn down after each completed execution (no lingering process).
    let pid: i32 = std::fs::read_to_string(h.workspace_root.join("e03-ws/fake-server.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !pid_alive(pid),
        "server process must be gone after completion"
    );
    let report = &done2["attempts"][1]["report"];
    assert_eq!(
        report["status"],
        json!("VerifiedCleanWithinSession"),
        "{report}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e03_server_transport_permission_request_reply_and_refusals() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (s, created) = h
        .call(&cookie, "POST", "/sessions", Some(&json!({
            "workspace_id": wid,
            "prompt": "ASK Create PERM_ONE.txt containing exactly PERM_OK. Do not modify any other file.",
            "client_request_id": "req-perm-1"
        })))
        .await;
    assert_eq!(s, 201, "{created}");
    let sid = created["id"].as_str().unwrap().to_string();

    // The real request identity from the runtime surfaces to the owner while the run waits.
    let t0 = Instant::now();
    let rid = loop {
        let (s, v) = h
            .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        assert_eq!(s, 200);
        if let Some(r) = v["pending_permissions"].as_array().and_then(|a| a.first()) {
            assert_eq!(r["action"], json!("edit"));
            assert_eq!(
                v["status"],
                json!("running"),
                "waiting for a human is not completed"
            );
            break r["id"].as_str().unwrap().to_string();
        }
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "no permission request surfaced: {v}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    assert!(
        !h.workspace_root.join("e03-ws/PERM_ONE.txt").exists(),
        "nothing written before approval"
    );

    // Refusals: permanent rules are not offered; an unknown request id never reaches the runtime.
    let (s, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/permissions/{rid}/reply"),
            Some(&json!({"decision": "always"})),
        )
        .await;
    assert_eq!(s, 400, "{v}");
    let (s, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/permissions/per_unknown/reply"),
            Some(&json!({"decision": "once"})),
        )
        .await;
    assert_eq!(s, 404, "{v}");
    assert!(!oc_log(&h).contains("reply per_unknown"));

    let (s, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/permissions/{rid}/reply"),
            Some(&json!({"decision": "once"})),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    let done = h.wait_session(&cookie, &sid, "completed", 40).await;
    assert_eq!(
        std::fs::read_to_string(h.workspace_root.join("e03-ws/PERM_ONE.txt")).unwrap(),
        "PERM_OK"
    );
    assert!(done["attempts"][0]["output"]
        .as_str()
        .unwrap()
        .contains("permission.asked"));
    assert!(oc_log(&h).contains(&format!("reply {rid} once")));
    let (_, v) = h
        .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert!(v["pending_permissions"].as_array().unwrap().is_empty());

    // Rejection is a real runtime outcome: the run fails, nothing is written.
    let (s, created2) = h
        .call(&cookie, "POST", "/sessions", Some(&json!({
            "workspace_id": wid,
            "prompt": "ASK Create PERM_TWO.txt containing exactly NO. Do not modify any other file.",
            "client_request_id": "req-perm-2"
        })))
        .await;
    assert_eq!(s, 201, "{created2}");
    let sid2 = created2["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    let rid2 = loop {
        let (_, v) = h
            .call(&cookie, "GET", &format!("/sessions/{sid2}"), None)
            .await;
        if let Some(r) = v["pending_permissions"].as_array().and_then(|a| a.first()) {
            break r["id"].as_str().unwrap().to_string();
        }
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "no second request: {v}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    let (s, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid2}/permissions/{rid2}/reply"),
            Some(&json!({"decision": "reject"})),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    let failed = h.wait_session(&cookie, &sid2, "failed", 40).await;
    assert!(!h.workspace_root.join("e03-ws/PERM_TWO.txt").exists());
    assert_eq!(failed["attempts"][0]["phase"], json!("FAILED"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e03_server_transport_cancel_interrupts_natively_and_cleans_tree() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (s, created) = h
        .call(&cookie, "POST", "/sessions", Some(&json!({
            "workspace_id": wid, "prompt": "HOLD until stopped", "client_request_id": "req-srv-hold-1"
        })))
        .await;
    assert_eq!(s, 201, "{created}");
    let sid = created["id"].as_str().unwrap().to_string();
    let running = h.wait_session(&cookie, &sid, "running", 30).await;
    // LIVE only with runtime evidence: the native id exists only once the server created the session.
    let t0 = Instant::now();
    let mut native = running["native_session_id"].clone();
    while native.is_null() {
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "native id never observed"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
        native = h
            .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
            .await
            .1["native_session_id"]
            .clone();
    }
    let pid: i32 = std::fs::read_to_string(h.workspace_root.join("e03-ws/fake-server.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(pid_alive(pid));

    let (s, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/messages"),
            Some(&json!({"prompt": "again", "client_request_id": "req-srv-hold-2"})),
        )
        .await;
    assert_eq!(s, 409, "follow-up while running: {v}");

    let (s, cancelled) = h
        .call(&cookie, "POST", &format!("/sessions/{sid}/cancel"), None)
        .await;
    assert_eq!(s, 200, "{cancelled}");
    assert_eq!(cancelled["status"], json!("cancelled"));
    assert_eq!(cancelled["native_session_id"], native);
    assert_eq!(
        cancelled["attempts"][0]["report"]["status"],
        json!("VerifiedCleanWithinSession")
    );
    assert!(
        oc_log(&h).contains("interrupt "),
        "official interrupt was requested before the tree was closed"
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!pid_alive(pid), "server process tree must be gone");
}

// ---------------------------------------------------------------------------------------------
// E04.01 — persistent session registry (HTTP level; DB level is in tests/registry.rs).
// ---------------------------------------------------------------------------------------------

async fn e04_complete_first_session(
    h: &Harness,
    cookie: &str,
    wid: &str,
    crid: &str,
) -> (String, Value) {
    let (s, created) = h
        .call(cookie, "POST", "/sessions", Some(&json!({
            "workspace_id": wid,
            "prompt": "Create E04_FIRST.txt containing exactly FIRST_OK. Do not modify any other file.",
            "client_request_id": crid
        })))
        .await;
    assert_eq!(s, 201, "create: {created}");
    let sid = created["id"].as_str().expect("sid").to_string();
    let done = h.wait_session(cookie, &sid, "completed", 30).await;
    (sid, done)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn e04_concurrent_followups_open_one_attempt_and_one_spawn() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (sid, done) = e04_complete_first_session(&h, &cookie, &wid, "req-e04-first01").await;
    assert_eq!(h.spawn_count(), 1);

    // The six identities of the registry are present and distinct.
    let id = &done["identity"];
    assert_eq!(id["hq_session_id"], json!(sid));
    assert_eq!(id["workspace_id"], json!(wid));
    assert_eq!(id["agent_profile"]["principal"], json!("owner"));
    let native = done["native_session_id"]
        .as_str()
        .expect("native")
        .to_string();
    assert_eq!(id["native_session_id"], json!(native));
    assert_ne!(native, sid, "HQ session id is not the native session id");
    assert_eq!(
        id["active_attempt_id"],
        Value::Null,
        "completed: nothing active"
    );
    assert!(id["executor"]["session_id"].is_string());
    assert!(
        done["attempts"][0]["executor_epoch"].as_i64().unwrap_or(0) > 0,
        "Executor generation recorded at dispatch: {}",
        done["attempts"][0]
    );
    // Execution state, connection state and freshness are three separate facts.
    assert_eq!(done["execution_state"], json!("completed"));
    assert_eq!(done["connection_state"], json!("none"));
    assert_eq!(done["freshness"], json!("final"));
    let rev_before = done["registry_rev"].as_i64().unwrap();

    // Six follow-ups at once, each with its own request id.
    let calls: Vec<_> = (0..6)
        .map(|i| {
            let (h, cookie, sid) = (&h, &cookie, &sid);
            async move {
                h.call(
                    cookie,
                    "POST",
                    &format!("/sessions/{sid}/messages"),
                    Some(&json!({
                        "prompt": "Create E04_SECOND.txt containing exactly SECOND_OK.",
                        "client_request_id": format!("req-e04-follow-{i:02}")
                    })),
                )
                .await
            }
        })
        .collect();
    let results = futures_util::future::join_all(calls).await;
    let created: Vec<_> = results.iter().filter(|(s, _)| *s == 201).collect();
    let refused: Vec<_> = results.iter().filter(|(s, _)| *s == 409).collect();
    assert_eq!(
        created.len(),
        1,
        "exactly one follow-up is accepted: {results:?}"
    );
    assert_eq!(refused.len(), 5, "the others are refused: {results:?}");
    for (_, v) in &refused {
        assert_eq!(v["error_code"], json!("ATTEMPT_RUNNING"), "{v}");
    }

    // The accepted one runs to completion on the SAME native session; one more spawn only.
    let after = h.wait_session(&cookie, &sid, "completed", 30).await;
    assert_eq!(
        after["attempts"].as_array().unwrap().len(),
        2,
        "one new attempt: {after}"
    );
    assert_eq!(after["native_session_id"], json!(native));
    assert_eq!(
        h.spawn_count(),
        2,
        "exactly one additional spawn for six follow-ups"
    );
    let active: Vec<_> = after["attempts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["terminal"] == json!(false))
        .collect();
    assert!(active.is_empty(), "no attempt left open");
    assert!(after["registry_rev"].as_i64().unwrap() > rev_before);
    let (s, list) = h.call(&cookie, "GET", "/sessions", None).await;
    assert_eq!(s, 200);
    assert_eq!(
        list["sessions"].as_array().map(|a| a.len()).unwrap_or(0),
        1,
        "{list}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn e04_concurrent_create_of_one_request_registers_one_session_and_one_spawn() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let calls: Vec<_> = (0..5)
        .map(|_| {
            let (h, cookie, wid) = (&h, &cookie, &wid);
            async move {
                h.call(
                    cookie,
                    "POST",
                    "/sessions",
                    Some(&json!({
                        "workspace_id": wid,
                        "prompt": "Create E04_RACE.txt containing exactly RACE_OK.",
                        "client_request_id": "req-e04-race-01"
                    })),
                )
                .await
            }
        })
        .collect();
    let results = futures_util::future::join_all(calls).await;
    let ids: std::collections::BTreeSet<_> = results
        .iter()
        .map(|(s, v)| {
            assert!(*s == 201 || *s == 200, "{s} {v}");
            v["id"].as_str().expect("id").to_string()
        })
        .collect();
    assert_eq!(ids.len(), 1, "one identity for one request: {results:?}");
    assert_eq!(results.iter().filter(|(s, _)| *s == 201).count(), 1);
    let sid = ids.into_iter().next().unwrap();
    let done = h.wait_session(&cookie, &sid, "completed", 30).await;
    assert_eq!(done["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(h.spawn_count(), 1, "one request, one spawn");
    let (_, list) = h.call(&cookie, "GET", "/sessions", None).await;
    assert_eq!(
        list["sessions"].as_array().map(|a| a.len()).unwrap_or(0),
        1,
        "{list}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e04_unknown_attempt_never_opens_a_new_attempt() {
    use agent_hq_backend::journal::Journal;
    use agent_hq_backend::session_state::{AttemptPhase, ExecutionState};
    use agent_hq_backend::session_store::{NewSession, Observation, RegisterOutcome};
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;

    // A dispatch whose outcome is unknown (ACK lost): the attempt exists, the Executor ledger
    // has no record yet, and HQ must neither respawn nor accept another instruction.
    let j = Journal::connect(
        &format!("ws://127.0.0.1:{}", h.surreal_port),
        "e03ns",
        "e03",
        "root",
        "e03-synthetic-pass",
    )
    .await
    .expect("journal");
    let sid = "ses-unk00000001";
    let outcome = j
        .register_session(&NewSession {
            sid,
            owner: "owner",
            client_request_id: "req-e04-unk-01",
            workspace_id: &wid,
            workspace_name: "e03-ws",
            title: "unknown dispatch",
            prompt: "first prompt",
            attempt_id: "ses-unk00000001-a1",
            command_id: "hq-ses-unk00000001-a1",
            work_context_json: "",
            profile_principal: "owner",
            profile_revision: 1,
        })
        .await
        .expect("register");
    assert!(matches!(outcome, RegisterOutcome::Created));
    j.attempt_update(
        "ses-unk00000001-a1",
        AttemptPhase::Unknown,
        "",
        0,
        "",
        false,
        "",
        "",
        None,
    )
    .await
    .expect("attempt unknown");
    j.update_agent_session(sid, ExecutionState::Unknown, "", "", 0, Observation::Local)
        .await
        .expect("session unknown");
    assert_eq!(h.spawn_count(), 0);

    let calls: Vec<_> = (0..4)
        .map(|i| {
            let (h, cookie) = (&h, &cookie);
            async move {
                h.call(
                    cookie,
                    "POST",
                    &format!("/sessions/{sid}/messages"),
                    Some(&json!({
                        "prompt": "try again",
                        "client_request_id": format!("req-e04-unk-f{i:02}")
                    })),
                )
                .await
            }
        })
        .collect();
    for (s, v) in futures_util::future::join_all(calls).await {
        assert_eq!(s, 409, "{v}");
        // R2A: an UNKNOWN attempt is unresolved (not "running"): same 409, honest code.
        assert_eq!(v["error_code"], json!("ATTEMPT_UNRESOLVED"), "{v}");
    }
    assert_eq!(h.spawn_count(), 0, "UNKNOWN must not cause a spawn");
    let (s, view) = h
        .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(s, 200, "{view}");
    assert_eq!(
        view["attempts"].as_array().unwrap().len(),
        1,
        "no new attempt: {view}"
    );
    assert_eq!(view["status"], json!("unknown"));
    assert_eq!(
        view["identity"]["active_attempt_id"],
        json!("ses-unk00000001-a1")
    );
    assert_ne!(
        view["status"],
        json!("completed"),
        "unknown is never shown as finished"
    );
    assert_eq!(
        view["freshness"],
        json!("unknown"),
        "live but never observed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e04_registry_identity_persists_across_control_plane_restart() {
    let mut h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (sid, before) = e04_complete_first_session(&h, &cookie, &wid, "req-e04-persist1").await;

    h.restart_server_sigkill().await;

    let (s, after) = h
        .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(s, 200, "{after}");
    for key in [
        "id",
        "identity",
        "profile",
        "native_session_id",
        "workspace_id",
        "execution_state",
        "connection_state",
        "registry_rev",
    ] {
        assert_eq!(after[key], before[key], "{key} changed across CP restart");
    }
    assert_eq!(
        after["attempts"][0]["executor_epoch"],
        before["attempts"][0]["executor_epoch"]
    );
    let (_, list) = h.call(&cookie, "GET", "/sessions", None).await;
    assert_eq!(list["sessions"].as_array().map(|a| a.len()).unwrap_or(0), 1);
    // The same create request after the restart returns the same identity, no new spawn.
    let (s, replay) = h
        .call(&cookie, "POST", "/sessions", Some(&json!({
            "workspace_id": wid,
            "prompt": "Create E04_FIRST.txt containing exactly FIRST_OK. Do not modify any other file.",
            "client_request_id": "req-e04-persist1"
        })))
        .await;
    assert_eq!(s, 200, "{replay}");
    assert_eq!(replay["id"], json!(sid));
    assert_eq!(h.spawn_count(), 1);
}

// ---------------------------------------------------------------------------------------------
// R2A — cancellation safety and active-claim integrity (HTTP level; DB level: tests/cancel_safety.rs)
// ---------------------------------------------------------------------------------------------

fn r2a_read_pid(h: &Harness, ws: &str, name: &str) -> Option<i32> {
    std::fs::read_to_string(h.workspace_root.join(ws).join(name))
        .ok()
        .and_then(|s| s.trim().parse().ok())
}

fn r2a_kill(pid: i32) {
    unsafe { libc::kill(pid, libc::SIGKILL) };
}

async fn r2a_journal(h: &Harness) -> agent_hq_backend::journal::Journal {
    agent_hq_backend::journal::Journal::connect(
        &format!("ws://127.0.0.1:{}", h.surreal_port),
        "e03ns",
        "e03",
        "root",
        "e03-synthetic-pass",
    )
    .await
    .expect("journal")
}

/// Start a session whose fake runtime keeps a `setsid` descendant alive; returns (sid, escape pid).
async fn r2a_start_escape_session(
    h: &Harness,
    cookie: &str,
    wid: &str,
    ws: &str,
    crid: &str,
) -> (String, i32) {
    let (s, created) = h
        .call(
            cookie,
            "POST",
            "/sessions",
            Some(&json!({
                "workspace_id": wid, "prompt": "ESCAPE hold this run", "client_request_id": crid
            })),
        )
        .await;
    assert_eq!(s, 201, "{created}");
    let sid = created["id"].as_str().expect("sid").to_string();
    h.wait_session(cookie, &sid, "running", 20).await;
    // the native id must be observed so a (wrongly accepted) follow-up could not hide behind it
    for _ in 0..40 {
        let (_, v) = h
            .call(cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        if v["native_session_id"].is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let pid = r2a_read_pid(h, ws, "escape.pid").expect("escape.pid");
    assert!(pid_alive(pid), "the descendant must be alive before cancel");
    (sid, pid)
}

fn r2a_followup(i: usize, tag: &str) -> Value {
    json!({
        "prompt": format!("Create R2A_{tag}_{i}.txt containing exactly R2A_{tag}_OK."),
        "client_request_id": format!("req-r2a-{tag}-{i:03}")
    })
}

/// T14 + T01 + T02 + T03 + T04 + T06: a cancellation whose process boundary is NOT empty (a
/// `setsid` descendant survives) must not be reported as a clean cancellation, must keep the
/// session blocked (concurrent follow-ups, CP restart), and must resolve only after the
/// descendant is gone and a new cancellation proves the boundary empty.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2a_surviving_descendant_is_cancel_unverified_and_blocks_new_execution() {
    let mut h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (sid, escape_pid) =
        r2a_start_escape_session(&h, &cookie, &wid, "e03-ws", "req-r2a-esc-0001").await;
    assert_eq!(h.spawn_count(), 1);

    // T06: the cancellation races four follow-ups. None may open an execution.
    let cancel_path = format!("/sessions/{sid}/cancel");
    let cancel_body = json!({});
    let cancel = h.call(&cookie, "POST", &cancel_path, Some(&cancel_body));
    let followups: Vec<_> = (0..4)
        .map(|i| {
            let (h, cookie, sid) = (&h, &cookie, &sid);
            async move {
                h.call(
                    cookie,
                    "POST",
                    &format!("/sessions/{sid}/messages"),
                    Some(&r2a_followup(i, "race")),
                )
                .await
            }
        })
        .collect();
    let (cancelled, raced) = tokio::join!(cancel, futures_util::future::join_all(followups));
    for (st, v) in &raced {
        assert_eq!(
            *st, 409,
            "follow-up racing the cancellation must be refused: {v}"
        );
    }
    assert_eq!(
        h.spawn_count(),
        1,
        "no execution may start while the stop is unproven"
    );

    // T14: honest status. The Executor could not prove the whole boundary empty.
    let (st, c) = cancelled;
    assert_eq!(st, 200, "{c}");
    assert_eq!(c["status"], json!("cancel_unverified"), "{c}");
    assert_eq!(c["cancellation"]["stop_requested"], json!(true), "{c}");
    assert_eq!(c["cancellation"]["stop_verified"], json!(false), "{c}");
    assert_eq!(
        c["cancellation"]["new_execution_blocked"],
        json!(true),
        "{c}"
    );
    let a1 = &c["attempts"][0];
    assert_eq!(a1["phase"], json!("CANCEL_UNVERIFIED"), "{c}");
    assert_eq!(
        a1["terminal"],
        json!(false),
        "CANCEL_UNVERIFIED is not terminal: {c}"
    );
    assert_eq!(a1["ended_ms"], Value::Null, "{c}");
    assert_eq!(a1["stop_verified"], json!(false));
    assert_eq!(a1["blocks_new_execution"], json!(true));
    assert_ne!(
        a1["report"]["status"],
        json!("VerifiedCleanWithinSession"),
        "a surviving descendant must not be reported as a clean cancellation: {c}"
    );
    assert_eq!(a1["report"]["boundary"], json!("session+ancestry"), "{c}");
    assert_eq!(c["identity"]["new_execution_blocked"], json!(true), "{c}");
    // The unverifiable process is not killed by HQ (ownership/containment is not proven).
    assert!(
        pid_alive(escape_pid),
        "HQ must not kill a process it cannot own"
    );

    // T01: the claim is kept.
    let j = r2a_journal(&h).await;
    let claim = j.active_claim(&sid).await.unwrap().expect("claim kept");
    assert_eq!(claim.attempt_id, format!("{sid}-a1"));
    assert_eq!(j.list_open_attempts().await.unwrap().len(), 1);

    // T02 + T03: sequential and 8 concurrent follow-ups are refused; no attempt, no spawn.
    let (st, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/messages"),
            Some(&r2a_followup(100, "seq")),
        )
        .await;
    assert_eq!(st, 409, "{v}");
    assert_eq!(v["error_code"], json!("ATTEMPT_UNRESOLVED"), "{v}");
    let calls: Vec<_> = (0..8)
        .map(|i| {
            let (h, cookie, sid) = (&h, &cookie, &sid);
            async move {
                h.call(
                    cookie,
                    "POST",
                    &format!("/sessions/{sid}/messages"),
                    Some(&r2a_followup(i, "conc")),
                )
                .await
            }
        })
        .collect();
    for (st, v) in futures_util::future::join_all(calls).await {
        assert_eq!(st, 409, "{v}");
        assert_eq!(v["error_code"], json!("ATTEMPT_UNRESOLVED"), "{v}");
    }
    assert_eq!(
        j.list_attempts(&sid).await.unwrap().len(),
        1,
        "no extra attempt"
    );
    assert_eq!(h.spawn_count(), 1, "no extra spawn");

    // T04: a Control Plane SIGKILL does not clear the protection.
    h.restart_server_sigkill().await;
    let cookie = h.login().await;
    let (_, v) = h
        .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(v["status"], json!("cancel_unverified"), "{v}");
    assert_eq!(v["attempts"][0]["terminal"], json!(false), "{v}");
    let (st, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/messages"),
            Some(&r2a_followup(200, "restart")),
        )
        .await;
    assert_eq!(st, 409, "{v}");
    assert_eq!(v["error_code"], json!("ATTEMPT_UNRESOLVED"), "{v}");
    assert_eq!(h.spawn_count(), 1);
    let j = r2a_journal(&h).await;
    assert!(j.active_claim(&sid).await.unwrap().is_some());

    // Resolution: only after the descendant is gone does a new cancellation prove the boundary
    // empty; then the claim is released exactly once and the session accepts a follow-up.
    let (st, again) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/cancel"),
            Some(&json!({})),
        )
        .await;
    assert_eq!(st, 200, "{again}");
    assert_eq!(
        again["status"],
        json!("cancel_unverified"),
        "still alive: a repeated cancel must stay unverified: {again}"
    );
    r2a_kill(escape_pid);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (st, done) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/cancel"),
            Some(&json!({})),
        )
        .await;
    assert_eq!(st, 200, "{done}");
    assert_eq!(done["status"], json!("cancelled"), "{done}");
    assert_eq!(done["cancellation"]["stop_verified"], json!(true), "{done}");
    assert_eq!(done["attempts"][0]["terminal"], json!(true), "{done}");
    assert!(
        j.active_claim(&sid).await.unwrap().is_none(),
        "claim released by verified evidence"
    );
    let (st, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/messages"),
            Some(&r2a_followup(300, "after")),
        )
        .await;
    assert_eq!(st, 201, "{v}");
    assert_eq!(h.spawn_count(), 2);
}

/// T16: a normal session that finishes with valid evidence still accepts a follow-up, and the
/// terminal evidence is traceable on the attempt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2a_normal_completion_with_valid_evidence_still_accepts_followup() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (sid, done) = e04_complete_first_session(&h, &cookie, &wid, "req-r2a-ok-0001").await;
    assert_eq!(done["attempts"][0]["terminal"], json!(true), "{done}");
    assert_eq!(
        done["attempts"][0]["blocks_new_execution"],
        json!(false),
        "{done}"
    );
    assert_eq!(
        done["attempts"][0]["report"]["terminal_evidence"]["source"],
        json!("executor_exit"),
        "terminal reason must be traceable: {done}"
    );
    let j = r2a_journal(&h).await;
    assert!(j.active_claim(&sid).await.unwrap().is_none());
    let (st, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/messages"),
            Some(&json!({
                "prompt": "Create R2A_FOLLOW.txt containing exactly R2A_FOLLOW_OK.",
                "client_request_id": "req-r2a-ok-f001"
            })),
        )
        .await;
    assert_eq!(st, 201, "{v}");
    h.wait_session(&cookie, &sid, "completed", 30).await;
    assert_eq!(h.spawn_count(), 2);
    assert!(j.active_claim(&sid).await.unwrap().is_none());
}

/// T17: an unresolved cancellation of one session blocks only that session.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2a_unresolved_session_does_not_block_other_sessions() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wa = h.register_workspace(&cookie, "e03-ws").await;
    let wb = h.register_workspace(&cookie, "other-ws").await;
    let (blocked, escape_pid) =
        r2a_start_escape_session(&h, &cookie, &wa, "e03-ws", "req-r2a-ind-0001").await;
    let (st, c) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{blocked}/cancel"),
            Some(&json!({})),
        )
        .await;
    assert_eq!(st, 200, "{c}");
    assert_eq!(c["status"], json!("cancel_unverified"), "{c}");

    let (other, done) = e04_complete_first_session(&h, &cookie, &wb, "req-r2a-ind-0002").await;
    assert_eq!(done["status"], json!("completed"), "{done}");
    let (st, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{other}/messages"),
            Some(&json!({
                "prompt": "Create R2A_IND.txt containing exactly R2A_IND_OK.",
                "client_request_id": "req-r2a-ind-f001"
            })),
        )
        .await;
    assert_eq!(st, 201, "an independent session must keep working: {v}");
    let (st, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{blocked}/messages"),
            Some(&r2a_followup(1, "ind")),
        )
        .await;
    assert_eq!(
        (st, v["error_code"].clone()),
        (409, json!("ATTEMPT_UNRESOLVED")),
        "{v}"
    );
    let (st, list) = h.call(&cookie, "GET", "/sessions", None).await;
    assert_eq!(st, 200, "{list}");
    assert_eq!(
        list["sessions"].as_array().map(|a| a.len()),
        Some(2),
        "{list}"
    );
    r2a_kill(escape_pid);
}

/// T15 (HTTP): an attempt that was registered but provably never reached the Executor
/// (ledger has no record after the grace window) resolves to FAILED and does not lock the session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2a_provably_never_dispatched_attempt_resolves_and_releases_the_claim() {
    use agent_hq_backend::session_store::{NewSession, RegisterOutcome};
    let mut h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let j = r2a_journal(&h).await;
    let r = j
        .register_session(&NewSession {
            sid: "ses-r2a00000001",
            owner: "owner",
            client_request_id: "req-r2a-pre-01",
            workspace_id: &wid,
            workspace_name: "e03-ws",
            title: "t",
            prompt: "never dispatched",
            attempt_id: "ses-r2a00000001-a1",
            command_id: "hq-ses-r2a00000001-a1",
            work_context_json: "",
            profile_principal: "owner",
            profile_revision: 1,
        })
        .await
        .unwrap();
    assert!(matches!(r, RegisterOutcome::Created));
    h.restart_server_sigkill().await;
    let cookie = h.login().await;
    let t0 = Instant::now();
    loop {
        let (_, v) = h
            .call(&cookie, "GET", "/sessions/ses-r2a00000001", None)
            .await;
        if v["status"] == json!("failed") {
            assert_eq!(
                v["attempts"][0]["report"]["terminal_evidence"]["source"],
                json!("ledger_absent"),
                "{v}"
            );
            break;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(90),
            "never resolved: {v}"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    assert_eq!(h.spawn_count(), 0, "nothing was ever spawned");
    assert!(j.active_claim("ses-r2a00000001").await.unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r1_http_executor_epoch_across_executor_restart() {
    let mut h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, c1) = h.call(&cookie, "POST", "/sessions", Some(&json!({
        "workspace_id": wid, "prompt": "Create E1.txt containing exactly E1_OK.", "client_request_id": "req-r1-ep-0001"
    }))).await;
    let sid1 = c1["id"].as_str().unwrap().to_string();
    let d1 = h.wait_session(&cookie, &sid1, "completed", 30).await;
    // Executor dies and a NEW Executor process starts on the same ledger.
    if let Some(mut c) = h.executor.take() { let _ = c.kill().await; let _ = c.wait().await; }
    tokio::time::sleep(Duration::from_millis(500)).await;
    h.spawn_executor().await;
    let (_, c2) = h.call(&cookie, "POST", "/sessions", Some(&json!({
        "workspace_id": wid, "prompt": "Create E2.txt containing exactly E2_OK.", "client_request_id": "req-r1-ep-0002"
    }))).await;
    let sid2 = c2["id"].as_str().unwrap().to_string();
    let d2 = h.wait_session(&cookie, &sid2, "completed", 30).await;
    let (e1, e2) = (d1["attempts"][0]["executor_epoch"].clone(), d2["attempts"][0]["executor_epoch"].clone());
    println!("R-EPOCH before restart epoch={e1} exec={} ; after restart epoch={e2} exec={}", d1["attempts"][0]["executor_session_id"], d2["attempts"][0]["executor_session_id"]);
    assert_ne!(e1, e2, "executor_epoch is identical across an Executor restart: it does not identify a generation");
}

async fn r2b_sql(h: &Harness, q: &str) {
    let c = surrealdb::Surreal::<surrealdb::engine::any::Any>::init();
    c.connect(format!("ws://127.0.0.1:{}", h.surreal_port))
        .await
        .expect("connect");
    c.signin(surrealdb::opt::auth::Root {
        username: "root".to_string(),
        password: "e03-synthetic-pass".to_string(),
    })
    .await
    .expect("signin");
    c.use_ns("e03ns").use_db("e03").await.expect("use");
    c.query(q.to_string())
        .await
        .expect("send")
        .check()
        .unwrap_or_else(|e| panic!("{q}: {e}"));
}

async fn r2b_create(
    h: &Harness,
    cookie: &str,
    wid: &str,
    prompt: &str,
    crid: &str,
) -> (u16, Value) {
    let body = json!({"workspace_id": wid, "prompt": prompt, "client_request_id": crid});
    h.call(cookie, "POST", "/sessions", Some(&body)).await
}

/// Session, attempts, claim and spawns agree.
async fn r2b_assert_consistent(h: &Harness, sid: &str, spawns_before: u64) {
    let j = r2a_journal(h).await;
    let s = j.get_agent_session(sid).await.unwrap().unwrap();
    let attempts = j.list_attempts(sid).await.unwrap();
    let claim = j.active_claim(sid).await.unwrap().map(|c| c.attempt_id);
    let last = attempts.last().unwrap();
    let ctx = format!(
        "{s:?} claim={claim:?} last={} {}",
        last.attempt_id, last.phase
    );
    let want = agent_hq_backend::session_state::ExecutionState::for_phase(last.attempt_phase());
    assert_eq!(s.execution_state(), want, "{ctx}");
    let open = (!last.attempt_phase().is_ended()).then(|| last.attempt_id.clone());
    assert_eq!(claim, open, "{ctx}");
    assert_eq!(
        attempts.len() as u64,
        h.spawn_count() - spawns_before,
        "{ctx}"
    );
    let numbers: Vec<i64> = attempts.iter().map(|a| a.attempt_no).collect();
    assert_eq!(numbers, (1..=attempts.len() as i64).collect::<Vec<_>>());
}

/// T15: the process is spawned but its acknowledgement cannot be stored. The claim stays, replays,
/// follow-ups and a Control Plane restart start nothing, and once the database accepts writes again
/// the attempt is bound and settled from the Executor ledger. One spawn in total.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2b_t15_unstored_acknowledgement_is_settled_by_the_same_control_plane() {
    r2b_unstored_acknowledgement(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2b_t15_unstored_acknowledgement_is_settled_after_a_control_plane_restart() {
    r2b_unstored_acknowledgement(true).await;
}

async fn r2b_unstored_acknowledgement(restart: bool) {
    let mut h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    r2b_sql(
        &h,
        "DEFINE FIELD OVERWRITE executor_session_id ON execution_attempt TYPE string \
         ASSERT $value = '';",
    )
    .await;
    let prompt = "Create R2B15.txt containing exactly R2B15_OK.";
    let (s, v) = r2b_create(&h, &cookie, &wid, prompt, "req-r2b-ack-0001").await;
    assert!(s >= 500, "the failure is reported, not hidden: {s} {v}");
    assert_eq!(h.spawn_count(), 1, "the process was started");
    let j = r2a_journal(&h).await;
    let sid = j.list_agent_sessions("owner").await.unwrap()[0].sid.clone();

    for pass in 0..2 {
        let followups: Vec<_> = (0..4)
            .map(|i| {
                let (h, cookie, sid) = (&h, &cookie, &sid);
                async move {
                    let path = format!("/sessions/{sid}/messages");
                    let body = r2a_followup(i, &format!("ACK{pass}"));
                    h.call(cookie, "POST", &path, Some(&body)).await
                }
            })
            .collect();
        for (s, v) in futures_util::future::join_all(followups).await {
            assert_eq!(s, 409, "{v}");
        }
        let replays: Vec<_> = (0..3)
            .map(|_| r2b_create(&h, &cookie, &wid, prompt, "req-r2b-ack-0001"))
            .collect();
        for (s, v) in futures_util::future::join_all(replays).await {
            assert_eq!(s, 200, "{v}");
            assert_eq!(v["id"], json!(sid));
        }
        assert_eq!(h.spawn_count(), 1, "pass {pass}");
        let claim = j.active_claim(&sid).await.unwrap().expect("claim kept");
        assert_eq!(claim.attempt_id, format!("{sid}-a1"));
        let a = &j.list_attempts(&sid).await.unwrap()[0];
        assert!(a.executor_session_id.is_empty() && a.ended_ms == 0, "{a:?}");
        if restart && pass == 0 {
            h.restart_server_sigkill().await;
        }
    }

    r2b_sql(
        &h,
        "DEFINE FIELD OVERWRITE executor_session_id ON execution_attempt TYPE string;",
    )
    .await;
    // No request drives this: the watcher alone must bind and settle it.
    let t0 = Instant::now();
    while j.active_claim(&sid).await.unwrap().is_some() {
        assert!(t0.elapsed() < Duration::from_secs(30), "never settled");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let a = &j.list_attempts(&sid).await.unwrap()[0];
    assert_eq!(a.phase, "COMPLETED");
    r2b_assert_consistent(&h, &sid, 0).await;
}

