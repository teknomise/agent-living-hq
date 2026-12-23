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
if [[ "$prompt" == *LEFTOVER* ]]; then
  # R4: the runtime ends normally and leaves a working process behind, outside its session.
  setsid bash -c 'while true; do date +%s%N >> heartbeat.log; sleep 0.1; done' >/dev/null 2>&1 </dev/null &
  echo $! > "$PWD/tool.pid"
  sleep 0.3
  printf '{"type":"text","sessionID":"%s","part":{"text":"done"}}\n' "$sess"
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
import base64, fcntl, json, os, secrets, subprocess, sys, threading, time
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
# Several servers may share one workspace: one writer at a time, and readers never see half a file.
def change(fn):
    with open(STATE + '.lock', 'w') as l:
        fcntl.flock(l, fcntl.LOCK_EX)
        d = load(); fn(d); tmp = STATE + '.' + str(os.getpid())
        with open(tmp, 'w') as f: json.dump(d, f)
        os.replace(tmp, STATE)
def emit(sid, typ, data=None, durable=True):
    seqs[sid] = seqs.get(sid, 0) + 1
    ev = {'id': 'evt_%d' % time.time_ns(), 'created': int(time.time() * 1000), 'type': typ,
          'data': dict({'sessionID': sid}, **(data or {}))}
    if durable: ev['durable'] = {'aggregateID': sid, 'seq': seqs[sid], 'version': 1}
    with lock:
        for q in subs: q.append(ev)
def run(sid, prompt):
    change(lambda d: d[sid].update(time={'created': d[sid]['time']['created'], 'busy': int(time.time() * 1000)}))
    emit(sid, 'session.execution.started')
    import re
    m = re.search(r'Create ([A-Za-z0-9_.]+) containing exactly ([A-Za-z0-9_]+)\.', prompt)
    # R4: a tool, as a shell tool of a runtime starts it. DETACH: in its own session, as the real
    # runtime does. DAEMON: `command &`, whose shell ends at once, so its parent is gone.
    beat = 'while true; do date +%s%N >> heartbeat.log; sleep 0.1; done'
    quiet = dict(stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if 'TOOL' in prompt:
        t = subprocess.Popen(['bash', '-c', "trap '' HUP; " + beat], start_new_session='DETACH' in prompt, **quiet)
        open('tool.pid', 'w').write(str(t.pid))
    if 'DAEMON' in prompt:
        subprocess.run(['bash', '-c', 'bash -c "%s" & echo $! > tool.pid' % beat], start_new_session=True, **quiet)
        time.sleep(0.5)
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
    change(lambda d: (d[sid]['time'].update(idle=int(time.time() * 1000)), d[sid].update(outcome='succeeded')))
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
            sid = 'ses_fake' + secrets.token_hex(5)
            change(lambda d: d.update({sid: {'time': {'created': int(time.time() * 1000)}, 'location': b.get('location')}}))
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
        for name in ["hold-sleep.pid", "hold.pid", "escape.pid", "tool.pid"] {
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

    let hold_pid: i32 = e03_pid(&h, "hold.pid").await;
    let sleep_pid: i32 = e03_pid(&h, "hold-sleep.pid").await;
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

/// The session is `running` as soon as the process exists; the fake runtime writes its pid files a
/// moment later.
async fn e03_pid(h: &Harness, name: &str) -> i32 {
    let path = h.workspace_root.join("e03-ws").join(name);
    let t0 = Instant::now();
    loop {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        if let Ok(pid) = text.trim().parse() {
            return pid;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "{name} never written"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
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
    let hold_pid: i32 = e03_pid(&h, "hold.pid").await;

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
    let pid: i32 = e03_pid(&h, "fake-server.pid").await;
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
    let pid: i32 = e03_pid(&h, "fake-server.pid").await;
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
            scope: None,
            acceptance: None,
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
    j.update_agent_session(
        sid,
        &format!("{sid}-a1"),
        None,
        ExecutionState::Unknown,
        "",
        "",
        0,
        Observation::Local,
    )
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
    // The pid file is written right after the fork: wait until `setsid` has really happened, else
    // the cancellation may truthfully end it as an ordinary member of the session.
    for _ in 0..100 {
        if unsafe { libc::getsid(pid) } == pid {
            return (sid, pid);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the descendant never left the session");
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
            scope: None,
            acceptance: None,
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

// ---------------------------------------------------------------------------------------------
// R2B — Executor identity and transaction integrity (HTTP level; DB level: tests/integrity.rs)
// ---------------------------------------------------------------------------------------------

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

/// T01 + T02 + T03 + T04 end to end: the instance is stored per attempt, survives a Control Plane
/// restart, changes with an Executor restart (the epoch does not), and the successor can neither
/// take over nor finish an attempt bound to its predecessor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2b_t01_t02_t03_t04_executor_identity_across_restarts() {
    let mut h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, first) = e04_complete_first_session(&h, &cookie, &wid, "req-r2b-id-0001").await;
    let (x1, epoch) = (
        first["attempts"][0]["executor_instance_id"].clone(),
        first["attempts"][0]["executor_epoch"].clone(),
    );
    assert!(
        x1.as_str().is_some_and(|s| s.starts_with("exi-")),
        "{first}"
    );
    assert_eq!(first["identity"]["executor"]["instance_id"], x1);

    // T02: only the Control Plane restarts.
    h.restart_server_sigkill().await;
    let cookie = h.login().await;
    let (s, held) = r2b_create(&h, &cookie, &wid, "HOLD this run", "req-r2b-id-0002").await;
    assert_eq!(s, 201, "{held}");
    let sid = held["id"].as_str().unwrap().to_string();
    let running = h.wait_session(&cookie, &sid, "running", 20).await;
    assert_eq!(running["attempts"][0]["executor_instance_id"], x1);

    // T01: the Executor restarts on the same ledger while that attempt is unresolved.
    if let Some(mut c) = h.executor.take() {
        let _ = c.kill().await;
    }
    h.spawn_executor().await;
    let spawns = h.spawn_count();
    let t0 = Instant::now();
    let view = loop {
        let (_, v) = h
            .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        let phase = v["attempts"][0]["phase"].as_str().unwrap_or("").to_string();
        // T04: the successor may only say "cannot tell" / "still there".
        assert!(
            ["RUNNING", "RECONCILED_RUNNING", "UNKNOWN"].contains(&phase.as_str()),
            "{v}"
        );
        if phase != "RUNNING" {
            break v;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "{v}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    assert_eq!(
        view["attempts"][0]["executor_instance_id"], x1,
        "not rebound"
    );
    let (s, v) = h
        .call(
            &cookie,
            "POST",
            &format!("/sessions/{sid}/messages"),
            Some(&r2a_followup(1, "INST")),
        )
        .await;
    assert_eq!(s, 409, "{v}");
    assert_eq!(h.spawn_count(), spawns, "no second execution");

    // T03: a new attempt gets the new instance; the epoch is unchanged.
    let w2 = h.register_workspace(&cookie, "other-ws").await;
    let (_, second) = e04_complete_first_session(&h, &cookie, &w2, "req-r2b-id-0003").await;
    let a = &second["attempts"][0];
    assert_ne!(a["executor_instance_id"], x1);
    assert!(a["executor_instance_id"].is_string());
    assert_eq!(a["executor_epoch"], epoch);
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
    assert!(a.executor_instance_id.starts_with("exi-"), "{a:?}");
    r2b_assert_consistent(&h, &sid, 0).await;
}

/// T16 (HTTP): stop requests land around the natural end of the instruction.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2b_t16_cancel_racing_completion_ends_consistently() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    for round in 0..8u64 {
        let spawns = h.spawn_count();
        let prompt = format!("Create R16_{round}.txt containing exactly R16_OK.");
        let crid = format!("req-r2b-cx-{round:04}");
        let (s, v) = r2b_create(&h, &cookie, &wid, &prompt, &crid).await;
        assert_eq!(s, 201, "{v}");
        let sid = v["id"].as_str().unwrap().to_string();
        tokio::time::sleep(Duration::from_millis(12 * round)).await;
        let path = format!("/sessions/{sid}/cancel");
        let body = json!({});
        let stop = || h.call(&cookie, "POST", &path, Some(&body));
        for (s, v) in futures_util::future::join_all([stop(), stop()]).await {
            assert!(
                s == 200 || (s == 409 && v["error_code"] == json!("NOT_RUNNING")),
                "{s} {v}"
            );
        }
        let j = r2a_journal(&h).await;
        let t0 = Instant::now();
        while j.active_claim(&sid).await.unwrap().is_some() {
            assert!(t0.elapsed() < Duration::from_secs(20), "round {round}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        r2b_assert_consistent(&h, &sid, spawns).await;
    }
}

/// T17 (HTTP): follow-ups hammer the session while instructions complete (R1 reproducer).
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2b_t17_followups_during_completion_keep_the_claim() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let prompt = "Create T0.txt containing exactly T0_OK.";
    let (_, v) = r2b_create(&h, &cookie, &wid, prompt, "req-r2b-tf-0001").await;
    let sid = v["id"].as_str().unwrap().to_string();
    let mut accepted = 0;
    for i in 0..30 {
        let path = format!("/sessions/{sid}/messages");
        let (a, b) = (r2a_followup(2 * i, "TF"), r2a_followup(2 * i + 1, "TF"));
        for (s, v) in futures_util::future::join_all([
            h.call(&cookie, "POST", &path, Some(&a)),
            h.call(&cookie, "POST", &path, Some(&b)),
        ])
        .await
        {
            assert!(s == 201 || s == 409, "{s} {v}");
            accepted += u64::from(s == 201);
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    assert!(accepted >= 2, "the race was exercised: {accepted}");
    let j = r2a_journal(&h).await;
    let t0 = Instant::now();
    while j.active_claim(&sid).await.unwrap().is_some() {
        assert!(t0.elapsed() < Duration::from_secs(30), "no settle");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    r2b_assert_consistent(&h, &sid, 0).await;
    assert_eq!(h.spawn_count(), 1 + accepted);
}

// ---------------------------------------------------------------------------------------------
// R2C — request identity, database faults and historical data end to end (registry level:
// tests/hardening.rs)
// ---------------------------------------------------------------------------------------------

/// A complete registration request; `edit` changes one field of it.
fn r2c_body(wid: &str, crid: &str, edit: impl FnOnce(&mut Value)) -> Value {
    let mut body = json!({
        "workspace_id": wid,
        "prompt": "Create R2C.txt containing exactly R2C_OK.",
        "client_request_id": crid,
        "task": {"scope": "only R2C.txt", "acceptance": "file exists"},
    });
    edit(&mut body);
    body
}

/// Cookie of a second account with its own login session.
async fn r2c_other_login(h: &Harness, principal: &str) -> String {
    use sha2::{Digest, Sha256};
    let token = format!("{principal}0123456789abcdef");
    let hash = format!("{:x}", Sha256::digest(token.as_bytes()));
    r2a_journal(h)
        .await
        .create_session(&hash, principal, 9_000_000_000_000)
        .await
        .expect("auth session");
    token
}

/// T01-T05 + T08: only the very same request is replayed, before and after a restart of the
/// Control Plane; every refusal is a 409 that says nothing about the earlier session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t01_t05_t08_request_id_is_bound_to_its_payload() {
    let mut h = Harness::start().await;
    let mut cookie = h.login().await;
    let wa = h.register_workspace(&cookie, "e03-ws").await;
    let wb = h.register_workspace(&cookie, "other-ws").await;
    let crid = "req-r2c-same-01";
    let same = r2c_body(&wa, crid, |_| {});
    let (s, first) = h.call(&cookie, "POST", "/sessions", Some(&same)).await;
    assert_eq!(s, 201, "{first}");
    let sid = first["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;

    for restarted in [false, true] {
        if restarted {
            h.restart_server_sigkill().await;
            cookie = h.login().await;
        }
        let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&same)).await;
        assert_eq!(
            (s, &v["id"], &v["replayed"]),
            (200, &json!(sid), &json!(true))
        );
        // Surrounding whitespace is not part of the instruction that was executed.
        let padded = r2c_body(&wa, crid, |b| {
            b["prompt"] = json!("  Create R2C.txt containing exactly R2C_OK.\n");
        });
        let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&padded)).await;
        assert_eq!((s, &v["id"]), (200, &json!(sid)));
        let different = [
            r2c_body(&wb, crid, |_| {}),
            r2c_body("ws-does-not-exist", crid, |_| {}),
            r2c_body(&wa, crid, |b| {
                b["prompt"] = json!("Create R2C.txt containing exactly R2C_ok.");
            }),
            r2c_body(&wa, crid, |b| b["task"]["scope"] = json!("anything")),
            r2c_body(&wa, crid, |b| b["task"]["acceptance"] = json!("reviewed")),
            r2c_body(&wa, crid, |b| b["task"] = Value::Null),
        ];
        for body in different {
            let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&body)).await;
            assert_eq!(
                (s, &v["error_code"]),
                (409, &json!("REQUEST_ID_REUSED")),
                "{body} -> {v}"
            );
            assert!(!v.to_string().contains(&sid), "{v}");
        }
    }
    assert_eq!(h.spawn_count(), 1);
    let (_, list) = h.call(&cookie, "GET", "/sessions", None).await;
    assert_eq!(list["sessions"].as_array().unwrap().len(), 1);
}

/// T06: another account using the same id learns nothing and gets its own session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t06_request_id_of_another_owner_leaks_nothing() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wa = h.register_workspace(&cookie, "e03-ws").await;
    let crid = "req-r2c-owner-1";
    let mine = r2c_body(&wa, crid, |_| {});
    let (s, first) = h.call(&cookie, "POST", "/sessions", Some(&mine)).await;
    assert_eq!(s, 201, "{first}");
    let sid = first["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;

    let other = r2c_other_login(&h, "mallory").await;
    // The identical body: the workspace is not theirs. Same answer as for an unused id.
    let (s, v) = h.call(&other, "POST", "/sessions", Some(&mine)).await;
    let unused = r2c_body(&wa, "req-r2c-unused1", |_| {});
    let (s2, v2) = h.call(&other, "POST", "/sessions", Some(&unused)).await;
    assert_eq!((s, &v), (s2, &v2), "the id must not be observable");
    assert_eq!((s, &v["error_code"]), (403, &json!("FORBIDDEN")));
    assert!(!v.to_string().contains(&sid), "{v}");
    let (s, _) = h
        .call(&other, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(s, 403);
    // In their own workspace the same id starts their own session.
    let wo = h.register_workspace(&other, "other-ws").await;
    let own = r2c_body(&wo, crid, |_| {});
    let (s, v) = h.call(&other, "POST", "/sessions", Some(&own)).await;
    assert_eq!(s, 201, "{v}");
    assert_ne!(v["id"], json!(sid));
    let (_, list) = h.call(&other, "GET", "/sessions", None).await;
    assert_eq!(list["sessions"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(h.spawn_count(), 2);
}

/// T07: eight concurrent requests with one id and different payloads.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2c_t07_concurrent_requests_with_one_id_never_mix() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wa = h.register_workspace(&cookie, "e03-ws").await;
    let wb = h.register_workspace(&cookie, "other-ws").await;
    for round in 0..4u64 {
        let crid = format!("req-r2c-race-{round}");
        let bodies: Vec<Value> = (0..8)
            .map(|i| {
                let ws = if i % 2 == 0 { &wa } else { &wb };
                r2c_body(ws, &crid, |b| {
                    if i >= 4 {
                        b["task"]["scope"] = json!(format!("scope {}", i / 2));
                    }
                })
            })
            .collect();
        let calls = bodies
            .iter()
            .map(|b| h.call(&cookie, "POST", "/sessions", Some(b)));
        let answers = futures_util::future::join_all(calls).await;
        let won: Vec<usize> = (0..8).filter(|i| answers[*i].0 == 201).collect();
        assert_eq!(won.len(), 1, "round {round}: {answers:?}");
        let (winner, id) = (&bodies[won[0]], &answers[won[0]].1["id"]);
        for (body, (s, v)) in bodies.iter().zip(&answers) {
            match s {
                200 | 201 => assert_eq!(
                    (body, &v["id"], &v["workspace_id"]),
                    (winner, id, &winner["workspace_id"]),
                    "wrong association"
                ),
                409 => {
                    assert_eq!(v["error_code"], json!("REQUEST_ID_REUSED"), "{v}");
                    assert_ne!(body, winner);
                }
                _ => panic!("{s} {v}"),
            }
        }
        assert_eq!(h.spawn_count(), round + 1, "one spawn per request id");
        h.wait_session(&cookie, id.as_str().unwrap(), "completed", 30)
            .await;
    }
}

/// T09 + T11: somebody else keeps writing the same rows during create, follow-up and completion.
/// No request ends in a generic 502, and no retry starts a second process.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r2c_t09_t11_conflicts_are_absorbed_and_never_spawn_twice() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let stop = std::sync::atomic::AtomicBool::new(false);
    let hammer = async {
        let c = surrealdb::Surreal::<surrealdb::engine::any::Any>::init();
        c.connect(format!("ws://127.0.0.1:{}", h.surreal_port))
            .await
            .unwrap();
        c.signin(surrealdb::opt::auth::Root {
            username: "root".to_string(),
            password: "e03-synthetic-pass".to_string(),
        })
        .await
        .unwrap();
        c.use_ns("e03ns").use_db("e03").await.unwrap();
        // Registry transactions stay open for a while; the other writer commits in the middle.
        c.query("DEFINE EVENT slow ON agent_session WHEN $before.registry_rev != $after.registry_rev THEN { sleep(8ms) };")
            .await
            .unwrap()
            .check()
            .unwrap();
        let mut wrote = 0;
        while !stop.load(Ordering::SeqCst) {
            let r = c
                .query(
                    "BEGIN; UPDATE agent_session SET title='x'; \
                     UPDATE execution_attempt SET output_truncated=false; COMMIT;",
                )
                .await;
            wrote += i32::from(r.is_ok_and(|r| r.check().is_ok()));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        wrote
    };
    let work = async {
        for i in 0..3 {
            let body = r2c_body(&wid, &format!("req-r2c-hammer{i}"), |_| {});
            let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&body)).await;
            assert_eq!(s, 201, "{v}");
            let sid = v["id"].as_str().unwrap().to_string();
            h.wait_session(&cookie, &sid, "completed", 30).await;
            let path = format!("/sessions/{sid}/messages");
            let (s, v) = h
                .call(&cookie, "POST", &path, Some(&r2a_followup(i, "HAM")))
                .await;
            assert_eq!(s, 201, "{v}");
            h.wait_session(&cookie, &sid, "completed", 30).await;
            r2b_assert_consistent(&h, &sid, 2 * i as u64).await;
        }
        stop.store(true, Ordering::SeqCst);
    };
    let (wrote, ()) = tokio::join!(hammer, work);
    assert!(wrote > 50, "too few foreign writes: {wrote}");
    assert_eq!(h.spawn_count(), 6);
}

/// T10: an unanswering database is 503 JOURNAL_UNAVAILABLE — not a login failure, not a conflict,
/// not a hanging request — and the retry of the interrupted request starts exactly one process.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t10_unavailable_database_is_reported_as_unavailable() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let body = r2c_body(&wid, "req-r2c-down-01", |_| {});
    let pid = h.surreal.as_ref().unwrap().id().unwrap() as i32;
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    let t0 = Instant::now();
    let password = json!({"principal": "owner", "password": OWNER_PASSWORD});
    let answer = tokio::time::timeout(Duration::from_secs(40), async {
        tokio::join!(
            h.call(&cookie, "POST", "/sessions", Some(&body)),
            raw(h.port, "POST", "/auth/login", Some(&password), &[]),
        )
    })
    .await;
    unsafe { libc::kill(pid, libc::SIGCONT) };
    let ((s, v), login) = answer.expect("the request must not hang");
    // The right password must not be called wrong because the database is away.
    let (login_status, _, login_text) = login.expect("login answer");
    assert_eq!(login_status, 503, "{login_text}");
    assert!(login_text.contains("JOURNAL_UNAVAILABLE"), "{login_text}");
    assert_eq!(
        (s, &v["error_code"]),
        (503, &json!("JOURNAL_UNAVAILABLE")),
        "{v} after {:?}",
        t0.elapsed()
    );
    assert_eq!(h.spawn_count(), 0);
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&body)).await;
    assert!([200, 201].contains(&s), "{s} {v}");
    h.wait_session(&cookie, v["id"].as_str().unwrap(), "completed", 30)
        .await;
    assert_eq!(h.spawn_count(), 1);
}

/// T13 + T15 + rule D: replays of historical requests never dispatch unless it is certain that
/// nothing was sent, that the request is the same, and that the session has one open attempt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2c_t13_t15_replays_of_damaged_sessions_never_dispatch() {
    use agent_hq_backend::session_store::NewSession;
    let mut h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let j = r2a_journal(&h).await;
    for name in ["two", "unknown", "lost", "clean"] {
        let sid = format!("ses-r2c-{name}");
        j.register_session(&NewSession {
            sid: &sid,
            owner: "owner",
            client_request_id: &format!("req-r2c-{name}1"),
            workspace_id: &wid,
            workspace_name: "e03-ws",
            title: "t",
            prompt: "Create R2C.txt containing exactly R2C_OK.",
            attempt_id: &format!("{sid}-a1"),
            command_id: &format!("hq-{sid}-a1"),
            work_context_json: "",
            scope: Some("only R2C.txt"),
            acceptance: Some("file exists"),
            profile_principal: "owner",
            profile_revision: 1,
        })
        .await
        .unwrap();
    }
    r2b_sql(
        &h,
        "CREATE execution_attempt SET attempt_id='ses-r2c-two-a2', sid='ses-r2c-two', \
         attempt_no=2, executor_session_id='', command_id='hq-two-2', client_request_id='req-x2', \
         prompt='p', phase='REQUESTED', native_session_id='', started_ms=time::millis(time::now()), \
         ended_ms=0, last_seq=0, output='', output_truncated=false, exit_json='', report_json='', \
         spawn_count=0; \
         UPDATE execution_attempt SET phase='UNKNOWN' WHERE sid='ses-r2c-unknown'; \
         UPDATE agent_session SET request_digest=NONE WHERE sid='ses-r2c-lost'; \
         UPDATE execution_attempt SET started_ms=time::millis(time::now()) + 600000;",
    )
    .await;
    let call = |name: &'static str| {
        let body = r2c_body(&wid, &format!("req-r2c-{name}1"), |_| {});
        let (h, cookie) = (&h, &cookie);
        async move { h.call(cookie, "POST", "/sessions", Some(&body)).await }
    };
    for name in ["two", "unknown"] {
        let (s, v) = call(name).await;
        assert_eq!(s, 200, "{v}");
        assert_eq!(v["identity"]["new_execution_blocked"], json!(true));
    }
    let (s, v) = call("lost").await;
    assert_eq!(
        (s, &v["error_code"], &v["session_id"]),
        (
            409,
            &json!("REQUEST_NOT_COMPARABLE"),
            &json!("ses-r2c-lost")
        ),
        "{v}"
    );
    assert_eq!(h.spawn_count(), 0, "nothing was dispatched");

    h.restart_server_sigkill().await;
    let cookie = h.login().await;
    for name in ["two", "unknown", "lost"] {
        let body = r2c_body(&wid, &format!("req-r2c-{name}1"), |_| {});
        let _ = h.call(&cookie, "POST", "/sessions", Some(&body)).await;
        let path = format!("/sessions/ses-r2c-{name}/messages");
        let (s, v) = h
            .call(&cookie, "POST", &path, Some(&r2a_followup(1, name)))
            .await;
        assert_eq!(s, 409, "{name}: {v}");
    }
    let (_, v) = h.call(&cookie, "GET", "/sessions/ses-r2c-two", None).await;
    assert_eq!(
        v["diagnostics"][0]["code"],
        json!("unresolved_attempt_without_claim"),
        "{v}"
    );
    assert_eq!(h.spawn_count(), 0, "nothing was dispatched after a restart");
    // The control: a session that was certainly never sent is still driven by its replay.
    let body = r2c_body(&wid, "req-r2c-clean1", |_| {});
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&body)).await;
    assert_eq!(s, 200, "{v}");
    h.wait_session(&cookie, "ses-r2c-clean", "completed", 30)
        .await;
    assert_eq!(h.spawn_count(), 1);
}

// ------------------------------------------------------------------------------------------- R4
// An execution has ended only when all of its processes have (R3-01, R3-02).

fn r4_beats(h: &Harness) -> u64 {
    std::fs::metadata(h.workspace_root.join("e03-ws/heartbeat.log"))
        .map(|m| m.len())
        .unwrap_or(0)
}

/// Whether the tool is still writing into the workspace.
async fn r4_writing(h: &Harness) -> bool {
    let before = r4_beats(h);
    tokio::time::sleep(Duration::from_millis(700)).await;
    r4_beats(h) > before
}

async fn r4_view(h: &Harness, cookie: &str, sid: &str) -> Value {
    let (s, v) = h
        .call(cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    assert_eq!(s, 200, "{v}");
    v
}

/// Start `prompt` and wait until its tool writes. Returns (cookie, session, tool pid).
async fn r4_start(h: &Harness, prompt: &str) -> (String, String, i32) {
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let body = json!({"workspace_id": wid, "prompt": prompt, "client_request_id": "req-r4-0001"});
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&body)).await;
    assert_eq!(s, 201, "{v}");
    let sid = v["id"].as_str().expect("id").to_string();
    let t0 = Instant::now();
    loop {
        let v = r4_view(h, &cookie, &sid).await;
        if v["native_session_id"].is_string() && r4_beats(h) > 0 {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(40), "{v}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let tool = r2a_read_pid(h, "e03-ws", "tool.pid").expect("tool.pid");
    assert!(pid_alive(tool));
    (cookie, sid, tool)
}

/// The report of the last attempt names the tool as a survivor.
fn r4_names_survivor(v: &Value, tool: i32, ended_by: &str) {
    let report = &v["attempts"].as_array().unwrap().last().unwrap()["report"];
    let escaped = report["escaped"].as_array().expect("escaped");
    assert!(escaped.contains(&json!(tool)), "{report}");
    assert_eq!(report["subtree_verified"], json!(false), "{report}");
    assert_eq!(report["ended_by"], json!(ended_by), "{report}");
}

/// T06 + T07 + T08: nothing is called verified, the claim is held, and nine simultaneous follow-ups
/// are refused with 409, without a new attempt or a spawn, while the tool is alive.
async fn r4_blocked(h: &Harness, cookie: &str, sid: &str, tool: i32) {
    let v = r4_view(h, cookie, sid).await;
    let last = v["attempts"].as_array().unwrap().last().unwrap();
    assert_eq!(last["terminal"], json!(false), "{v}");
    assert_ne!(last["stop_verified"], json!(true), "{v}");
    assert_eq!(v["identity"]["new_execution_blocked"], json!(true), "{v}");
    let j = r2a_journal(h).await;
    let claim = j.active_claim(sid).await.unwrap().expect("claim kept");
    assert_eq!(json!(claim.attempt_id), last["attempt_id"]);
    let attempts = j.list_attempts(sid).await.unwrap().len();
    let spawns = h.spawn_count();
    let messages = format!("/sessions/{sid}/messages");
    let calls = (0..9).map(|i| {
        let messages = &messages;
        async move {
            let crid = format!("req-r4-next-{i:02}");
            let body = json!({"prompt": "HOLD next", "client_request_id": crid});
            h.call(cookie, "POST", messages, Some(&body)).await
        }
    });
    for (s, v) in futures_util::future::join_all(calls).await {
        assert_eq!(
            (s, &v["error_code"]),
            (409, &json!("ATTEMPT_UNRESOLVED")),
            "{v}"
        );
    }
    assert_eq!(h.spawn_count(), spawns, "no additional spawn");
    assert_eq!(j.list_attempts(sid).await.unwrap().len(), attempts);
    assert!(
        pid_alive(tool),
        "a process outside the session is not signalled"
    );
}

/// T12 + T14: once the tool is gone the attempt settles by itself, and the next one runs. Nothing
/// that still arrives for the settled attempt changes the new one.
async fn r4_settles_and_continues(h: &Harness, cookie: &str, sid: &str, tool: i32, want: &str) {
    r2a_kill(tool);
    let done = h.wait_session(cookie, sid, want, 30).await;
    let a1 = done["attempts"][0].clone();
    assert_eq!(a1["report"]["subtree_verified"], json!(true), "{a1}");
    assert_eq!(a1["terminal"], json!(true), "{a1}");
    assert_eq!(
        done["identity"]["new_execution_blocked"],
        json!(false),
        "{done}"
    );
    let body = json!({"prompt": "HOLD again", "client_request_id": "req-r4-after"});
    let path = format!("/sessions/{sid}/messages");
    let (s, v) = h.call(cookie, "POST", &path, Some(&body)).await;
    assert_eq!(s, 201, "{v}");
    h.wait_session(cookie, sid, "running", 20).await;
    assert_eq!(h.spawn_count(), 2);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let later = r4_view(h, cookie, sid).await;
    assert_eq!(later["attempts"][0]["phase"], a1["phase"]);
    assert_eq!(later["attempts"][0]["ended_ms"], a1["ended_ms"]);
    assert_eq!(later["attempts"][1]["terminal"], json!(false), "{later}");
    assert_eq!(later["status"], json!("running"), "{later}");
}

/// T01, T07, T08, T09 (R3-01): the runtime is killed while its tool works in another session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r4_t01_runtime_dies_while_its_tool_still_runs() {
    let mut h = Harness::start_with("server").await;
    let (cookie, sid, tool) = r4_start(&h, "TOOL DETACH HOLD").await;
    r2a_kill(r2a_read_pid(&h, "e03-ws", "fake-server.pid").unwrap());
    let v = h.wait_session(&cookie, &sid, "unknown", 20).await;
    r4_names_survivor(&v, tool, "runtime_exit");
    assert!(r4_writing(&h).await);
    r4_blocked(&h, &cookie, &sid, tool).await;
    h.restart_server_sigkill().await;
    let cookie = h.login().await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    r4_blocked(&h, &cookie, &sid, tool).await;
    r4_settles_and_continues(&h, &cookie, &sid, tool, "failed").await;
}

/// T01 (R3-01, second form): the tool shares the runtime's session, so it is certainly ours and is
/// cleaned up. The claim may only go once the tool is dead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r4_t01_runtime_dies_and_its_session_is_cleaned_up_first() {
    let h = Harness::start_with("server").await;
    let (cookie, sid, tool) = r4_start(&h, "TOOL HOLD").await;
    let j = r2a_journal(&h).await;
    r2a_kill(r2a_read_pid(&h, "e03-ws", "fake-server.pid").unwrap());
    let t0 = Instant::now();
    while j.active_claim(&sid).await.unwrap().is_some() {
        assert!(t0.elapsed() < Duration::from_secs(20));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!pid_alive(tool), "claim released while the tool was alive");
    assert!(!r4_writing(&h).await, "nothing writes after the claim");
    let v = h.wait_session(&cookie, &sid, "failed", 5).await;
    assert_eq!(
        v["attempts"][0]["report"]["subtree_verified"],
        json!(true),
        "{v}"
    );
}

/// T02: the CLI runtime ends with success and leaves a process behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r4_t02_normal_exit_with_a_leftover_is_not_completed() {
    let h = Harness::start().await;
    let (cookie, sid, tool) = r4_start(&h, "LEFTOVER").await;
    let v = h.wait_session(&cookie, &sid, "unknown", 20).await;
    r4_names_survivor(&v, tool, "runtime_exit");
    r4_blocked(&h, &cookie, &sid, tool).await;
    r4_settles_and_continues(&h, &cookie, &sid, tool, "completed").await;
}

/// T03 + T04 + T06 + T09 (R3-02): `command &` lost its parent long before the stop. The stop is not
/// verified while it lives; a repeated stop is, once it is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r4_t03_stop_with_an_orphaned_background_process_is_not_verified() {
    let mut h = Harness::start_with("server").await;
    let (cookie, sid, tool) = r4_start(&h, "DAEMON HOLD").await;
    let cancel = format!("/sessions/{sid}/cancel");
    let (s, c) = h.call(&cookie, "POST", &cancel, Some(&json!({}))).await;
    assert_eq!((s, &c["status"]), (200, &json!("cancel_unverified")), "{c}");
    assert_eq!(c["cancellation"]["stop_verified"], json!(false), "{c}");
    r4_names_survivor(&c, tool, "cancel");
    r4_blocked(&h, &cookie, &sid, tool).await;
    h.restart_server_sigkill().await;
    let cookie = h.login().await;
    r4_blocked(&h, &cookie, &sid, tool).await;
    r2a_kill(tool);
    let (s, c) = h.call(&cookie, "POST", &cancel, Some(&json!({}))).await;
    assert_eq!((s, &c["status"]), (200, &json!("cancelled")), "{c}");
    assert_eq!(c["cancellation"]["stop_verified"], json!(true), "{c}");
}

/// T03 (R3-02): the instruction succeeds, its background process goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r4_t03_success_with_an_orphaned_background_process_is_not_completed() {
    let h = Harness::start_with("server").await;
    let prompt = "DAEMON Create R4.txt containing exactly R4_OK.";
    let (cookie, sid, tool) = r4_start(&h, prompt).await;
    let v = h.wait_session(&cookie, &sid, "unknown", 20).await;
    r4_names_survivor(&v, tool, "native_outcome");
    r4_blocked(&h, &cookie, &sid, tool).await;
    r4_settles_and_continues(&h, &cookie, &sid, tool, "completed").await;
}

/// T13: the runtime cannot be started. Nothing ran, so nothing stays blocked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r4_t13_a_runtime_that_never_started_leaves_no_claim() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (bin, away) = (h.dir.join("fake-oc-server.py"), h.dir.join("away"));
    std::fs::rename(&bin, &away).unwrap();
    let body = json!({"workspace_id": wid, "prompt": "HOLD", "client_request_id": "req-r4-none-1"});
    let (s, v) = h.call(&cookie, "POST", "/sessions", Some(&body)).await;
    assert_eq!((s, &v["error_code"]), (502, &json!("NOT_SPAWNED")), "{v}");
    assert_eq!(h.spawn_count(), 0);
    let (_, list) = h.call(&cookie, "GET", "/sessions", None).await;
    assert_eq!(list["sessions"][0]["status"], json!("failed"), "{list}");
    let sid = list["sessions"][0]["id"].as_str().unwrap();
    let j = r2a_journal(&h).await;
    assert!(j.active_claim(sid).await.unwrap().is_none());
    assert!(j.list_open_attempts().await.unwrap().is_empty());
    std::fs::rename(&away, &bin).unwrap();
    e04_complete_first_session(&h, &cookie, &wid, "req-r4-none-2").await;
}
