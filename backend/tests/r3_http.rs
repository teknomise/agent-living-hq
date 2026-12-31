// Historical regression: the 15 HTTP tests of the independent review E04-B1-R3.
//
// Where it comes from: assembled by docs/verification/e04-b1-r3/tests/gen.py from the harness of
// tests/sessions.rs of that time (the first 622 lines) and docs/verification/e04-b1-r3/tests/
// body_http.rs. The body differs from body_http.rs in two recorded places: r3_g expects 502
// instead of 503 (E04.06 N2, docs/verification/e04-06/README.md) and r3_j3 counts what waits
// (E04.03, docs/verification/e04-03/tests/r3_http.adapted.diff).
//
// It keeps its own copy of the harness on purpose: it pins what the review ran against. It is not
// part of the main suite. Run it with:
//   cargo test --locked --features historical --test r3_http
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

static OLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn bin_env(name: &str) -> &'static str {
    if OLD.load(Ordering::SeqCst) && name != "fixture" {
        return Box::leak(format!("/work/old-bin/agent-hq-{name}").into_boxed_str());
    }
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
  setsid bash -c 'while true; do date +%s%N >> tool-heartbeat.log; sleep 0.1; done' >/dev/null 2>&1 </dev/null &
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
    beat = 'while true; do date +%s%N >> tool-heartbeat.log; sleep 0.1; done'
    quiet = dict(stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if 'TOOL' in prompt:
        t = subprocess.Popen(['bash', '-c', "trap '' HUP; " + beat], start_new_session='DETACH' in prompt, **quiet)
        open('tool.pid', 'w').write(str(t.pid))
    if 'DAEMON' in prompt:
        subprocess.run(['bash', '-c', 'bash -c "%s" & echo $! > tool.pid' % beat], start_new_session=True, **quiet)
        time.sleep(0.5)
    if 'HOLD' in prompt or 'TOOL' in prompt:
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
    cp_db_port: Option<u16>,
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
            cp_db_port: None,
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
                format!(
                    "ws://127.0.0.1:{}",
                    self.cp_db_port.unwrap_or(self.surreal_port)
                ),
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

// ============================================================================================
// AHQ-E04-B1-R3 independent review tests (HTTP level, real server + executor + SurrealDB, FAKE runtime)
// ============================================================================================
use std::sync::{Arc, Mutex};

fn ws_pid(h: &Harness, name: &str) -> Option<i32> {
    std::fs::read_to_string(h.workspace_root.join("e03-ws").join(name))
        .ok()
        .and_then(|s| s.trim().parse().ok())
}

async fn journal(h: &Harness) -> agent_hq_backend::journal::Journal {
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

async fn post(h: &Harness, cookie: &str, path: &str, body: Value) -> (u16, Value) {
    h.call(cookie, "POST", path, Some(&body)).await
}

async fn view(h: &Harness, cookie: &str, sid: &str) -> Value {
    h.call(cookie, "GET", &format!("/sessions/{sid}"), None)
        .await
        .1
}

fn heartbeat_len(h: &Harness) -> u64 {
    std::fs::metadata(h.workspace_root.join("e03-ws/tool-heartbeat.log"))
        .map(|m| m.len())
        .unwrap_or(0)
}

/// The runtime process dies by itself (crash / OOM kill) while a tool it started is still working in
/// the workspace. HQ must not call the attempt ended and must not open a second execution.
async fn runtime_dies_tool_survives(prompt: &str) {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (s, v) = post(
        &h,
        &cookie,
        "/sessions",
        json!({"workspace_id": wid, "prompt": prompt, "client_request_id": "req-r3-crash-01"}),
    )
    .await;
    assert_eq!(s, 201, "{v}");
    let sid = v["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    let (root, tool) = loop {
        let v = view(&h, &cookie, &sid).await;
        if v["native_session_id"].is_string() {
            if let (Some(r), Some(t)) = (ws_pid(&h, "fake-server.pid"), ws_pid(&h, "tool.pid")) {
                if pid_alive(t) && heartbeat_len(&h) > 0 {
                    break (r, t);
                }
            }
        }
        assert!(t0.elapsed() < Duration::from_secs(40), "{v}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    println!(
        "R3 root={root} tool={tool} tool_sid={} root_sid={}",
        unsafe { libc::getsid(tool) },
        unsafe { libc::getsid(root) }
    );
    // Closure of E04.01: the safety invariant itself. While a process of the attempt lives, or is
    // not proven stopped, the claim stays and a follow-up is refused. Once the stop is proven, a
    // follow-up is allowed. Checked without a pause from the moment the runtime is killed.
    let j = journal(&h).await;
    unsafe { libc::kill(root, libc::SIGKILL) };
    let (t0, mut refused, mut tool_died) = (Instant::now(), 0, None);
    let accepted = loop {
        let n = refused;
        // The order of each round matters: the claim and the answer are read BEFORE the process.
        let claim = j.active_claim(&sid).await.unwrap();
        let (s, f) = post(&h, &cookie, &format!("/sessions/{sid}/messages"),
            json!({"prompt": "HOLD second instruction", "client_request_id": format!("req-r3-crash-n{n:04}")})).await;
        let alive = pid_alive(tool);
        if !alive && tool_died.is_none() {
            tool_died = Some(t0.elapsed());
        }
        assert!(
            claim.is_some() || !alive,
            "claim released while a process of the attempt is still alive"
        );
        if s == 201 {
            assert!(
                !alive,
                "follow-up accepted while a process of the attempt is still alive"
            );
            break Some(t0.elapsed());
        }
        assert_eq!(s, 409, "{f}");
        assert_eq!(h.spawn_count(), 1, "a refused follow-up spawns nothing");
        refused += 1;
        if alive && t0.elapsed() > Duration::from_secs(13) {
            break None;
        }
        assert!(t0.elapsed() < Duration::from_secs(40), "{f}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let first = view(&h, &cookie, &sid).await["attempts"][0].clone();
    println!(
        "R3 invariant: refused={refused} tool_died={tool_died:?} accepted={accepted:?} phase={} report={}",
        first["phase"], first["report"]
    );
    if accepted.is_none() {
        // Still alive: nothing may have ended. Ending it is what unblocks the session.
        assert_eq!(first["terminal"], json!(false), "{first}");
        unsafe { libc::kill(tool, libc::SIGKILL) };
        let t1 = Instant::now();
        while j.active_claim(&sid).await.unwrap().is_some() {
            assert!(
                t1.elapsed() < Duration::from_secs(20),
                "a proven stop releases the claim"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (s, f) = post(
            &h,
            &cookie,
            &format!("/sessions/{sid}/messages"),
            json!({"prompt": "HOLD second instruction", "client_request_id": "req-r3-crash-after"}),
        )
        .await;
        assert_eq!(s, 201, "{f}");
    }
    let first = view(&h, &cookie, &sid).await["attempts"][0].clone();
    assert_eq!(
        first["report"]["subtree_verified"],
        json!(true),
        "released with proof: {first}"
    );
    assert_eq!(h.spawn_count(), 2);
    // The order, from the tool's own clock: its last sign of life comes before the recorded end.
    let beats =
        std::fs::read_to_string(h.workspace_root.join("e03-ws/tool-heartbeat.log")).unwrap();
    let last_beat = beats
        .lines()
        .filter_map(|l| l.parse::<i64>().ok())
        .max()
        .unwrap()
        / 1_000_000;
    let ended = first["ended_ms"].as_i64().unwrap();
    println!("R3 order: last_beat_ms={last_beat} ended_ms={ended}");
    assert!(
        last_beat <= ended,
        "the end was recorded before the tool stopped"
    );
    let root2 = ws_pid(&h, "fake-server.pid").unwrap();
    unsafe { libc::kill(root2, libc::SIGKILL) };
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_i1_runtime_dies_detached_tool_survives() {
    runtime_dies_tool_survives("TOOL DETACH long command").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_i2_runtime_dies_same_session_tool_survives() {
    runtime_dies_tool_survives("TOOL NOHUP long command").await;
}

/// Control: the very same surviving tool, but stopped through HQ instead of a crash.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_i3_control_cancel_with_detached_tool_is_blocked() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(&h, &cookie, "/sessions",
        json!({"workspace_id": wid, "prompt": "TOOL DETACH x", "client_request_id": "req-r3-ctl-001"})).await;
    let sid = v["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    while heartbeat_len(&h) == 0 || !view(&h, &cookie, &sid).await["native_session_id"].is_string()
    {
        assert!(t0.elapsed() < Duration::from_secs(40));
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let (s, c) = post(&h, &cookie, &format!("/sessions/{sid}/cancel"), json!({})).await;
    println!(
        "R3 cancel: http={s} {} report={}",
        c["cancellation"], c["attempts"][0]["report"]
    );
    assert_eq!(c["cancellation"]["stop_verified"], json!(false));
    let (s, f) = post(
        &h,
        &cookie,
        &format!("/sessions/{sid}/messages"),
        json!({"prompt": "again", "client_request_id": "req-r3-ctl-002"}),
    )
    .await;
    assert_eq!((s, h.spawn_count()), (409, 1), "{f}");
}

/// CLI transport (fallback): the runtime ends normally but leaves a process behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_i4_cli_normal_exit_leaves_process() {
    let h = Harness::start().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(
        &h,
        &cookie,
        "/sessions",
        json!({"workspace_id": wid, "prompt": "LEFTOVER x", "client_request_id": "req-r3-cli-001"}),
    )
    .await;
    let sid = v["id"].as_str().unwrap().to_string();
    tokio::time::sleep(Duration::from_secs(14)).await;
    let v = view(&h, &cookie, &sid).await;
    let tool = ws_pid(&h, "tool.pid").unwrap();
    println!(
        "R3 cli: tool_alive={} status={} blocked={} report={}",
        pid_alive(tool),
        v["status"],
        v["identity"]["new_execution_blocked"],
        v["attempts"][0]["report"]
    );
    let ok = !pid_alive(tool) || v["identity"]["new_execution_blocked"] == json!(true);
    unsafe { libc::kill(tool, libc::SIGKILL) };
    assert!(
        ok,
        "claim released while a process of the attempt is still alive"
    );
}

// ------------------------------------------------------------------ database answers that get lost

#[derive(Clone, Copy, PartialEq)]
enum Lose {
    /// The database gets and commits the statement; its answer never arrives.
    Answer,
    /// The statement itself never reaches the database.
    Request,
}

#[derive(Default)]
struct Ctl {
    marker: Option<(Vec<u8>, Lose)>,
    hole_until: Option<Instant>,
    hits: u32,
}

/// WebSocket-frame aware TCP proxy between the Control Plane and SurrealDB.
struct Proxy {
    port: u16,
    ctl: Arc<Mutex<Ctl>>,
}

async fn frame(r: &mut tokio::net::tcp::OwnedReadHalf) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let mut raw = vec![0u8; 2];
    r.read_exact(&mut raw).await?;
    let (masked, l7) = (raw[1] & 0x80 != 0, raw[1] & 0x7f);
    let ext = match l7 {
        126 => 2,
        127 => 8,
        _ => 0,
    };
    let mut b = vec![0u8; ext];
    r.read_exact(&mut b).await?;
    let len = match ext {
        0 => l7 as usize,
        _ => b.iter().fold(0usize, |a, x| (a << 8) | *x as usize),
    };
    raw.extend(&b);
    let mut mask = [0u8; 4];
    if masked {
        r.read_exact(&mut mask).await?;
        raw.extend(mask);
    }
    let mut p = vec![0u8; len];
    r.read_exact(&mut p).await?;
    raw.extend(&p);
    if masked {
        p.iter_mut()
            .enumerate()
            .for_each(|(i, x)| *x ^= mask[i % 4]);
    }
    Ok((raw, p))
}

async fn head(r: &mut tokio::net::tcp::OwnedReadHalf) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    while !v.ends_with(b"\r\n\r\n") {
        v.push(r.read_u8().await?);
    }
    Ok(v)
}

impl Proxy {
    async fn start(db: u16) -> Self {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let ctl = Arc::new(Mutex::new(Ctl::default()));
        let shared = ctl.clone();
        tokio::spawn(async move {
            while let Ok((c, _)) = l.accept().await {
                let Ok(s) = TcpStream::connect(("127.0.0.1", db)).await else {
                    continue;
                };
                let ((mut cr, mut cw), (mut sr, mut sw)) = (c.into_split(), s.into_split());
                let (a, b) = (shared.clone(), shared.clone());
                tokio::spawn(async move {
                    let h = head(&mut cr).await?;
                    sw.write_all(&h).await?;
                    loop {
                        let (raw, p) = frame(&mut cr).await?;
                        let lost = {
                            let mut k = a.lock().unwrap();
                            let hit = k
                                .marker
                                .as_ref()
                                .filter(|(m, _)| p.windows(m.len()).any(|w| w == &m[..]))
                                .map(|(_, l)| *l);
                            if hit.is_some() {
                                k.hits += 1;
                                k.marker = None;
                            }
                            if hit == Some(Lose::Answer) {
                                k.hole_until = Some(Instant::now() + Duration::from_millis(11_000));
                            }
                            hit == Some(Lose::Request)
                        };
                        if !lost {
                            sw.write_all(&raw).await?;
                        }
                    }
                    #[allow(unreachable_code)]
                    Ok::<_, std::io::Error>(())
                });
                tokio::spawn(async move {
                    let h = head(&mut sr).await?;
                    cw.write_all(&h).await?;
                    loop {
                        let (raw, _) = frame(&mut sr).await?;
                        let hole = b
                            .lock()
                            .unwrap()
                            .hole_until
                            .is_some_and(|t| Instant::now() < t);
                        if !hole {
                            cw.write_all(&raw).await?;
                        }
                    }
                    #[allow(unreachable_code)]
                    Ok::<_, std::io::Error>(())
                });
            }
        });
        Proxy { port, ctl }
    }

    fn lose(&self, marker: &str, what: Lose) {
        let mut c = self.ctl.lock().unwrap();
        c.marker = Some((marker.as_bytes().to_vec(), what));
        c.hits = 0;
    }

    fn hits(&self) -> u32 {
        self.ctl.lock().unwrap().hits
    }
}

async fn proxied() -> (Harness, Proxy, String, String) {
    let mut h = Harness::start_with("server").await;
    let p = Proxy::start(h.surreal_port).await;
    h.cp_db_port = Some(p.port);
    h.restart_server_sigkill().await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    (h, p, cookie, wid)
}

const OK1: &str = "Create A1.txt containing exactly OK. Do not modify any other file.";

/// F: the follow-up transaction commits but the answer is lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_f1_followup_commit_answer_lost_no_duplicate_dispatch() {
    let (h, p, cookie, wid) = proxied().await;
    let (s, v) = post(
        &h,
        &cookie,
        "/sessions",
        json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-f1-0001"}),
    )
    .await;
    assert_eq!(s, 201, "{v}");
    let sid = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;
    p.lose("CREATE session_active_attempt", Lose::Answer);
    let msg = json!({"prompt": "HOLD second", "client_request_id": "req-r3-f1-0002"});
    let path = format!("/sessions/{sid}/messages");
    let (s, v) = post(&h, &cookie, &path, msg.clone()).await;
    let a = journal(&h).await.list_attempts(&sid).await.unwrap();
    println!(
        "R3 F1 lost: http={s} code={} hits={} attempts={} phase={} spawns={}",
        v["error_code"],
        p.hits(),
        a.len(),
        a.last().unwrap().phase,
        h.spawn_count()
    );
    assert_eq!(
        (s, p.hits(), a.len(), h.spawn_count()),
        (503, 1, 2, 1),
        "{v}"
    );
    tokio::time::sleep(Duration::from_millis(1500)).await;
    // same request eight times at once, together with four different ones
    let calls = (0..12).map(|i| {
        let (h, cookie, path) = (&h, &cookie, &path);
        let body = if i < 8 {
            msg.clone()
        } else {
            json!({"prompt": "HOLD other", "client_request_id": format!("req-r3-f1-x{i:03}")})
        };
        async move { post(h, cookie, path, body).await }
    });
    let r = futures_util::future::join_all(calls).await;
    println!(
        "R3 F1 retry: {:?}",
        r.iter()
            .map(|(s, v)| format!("{s}:{}", v["error_code"]))
            .collect::<Vec<_>>()
    );
    assert!(r[..8].iter().all(|(s, _)| *s == 200) && r[8..].iter().all(|(s, _)| *s == 409));
    h.wait_session(&cookie, &sid, "running", 30).await;
    assert_eq!(h.spawn_count(), 2);
    assert_eq!(
        journal(&h).await.list_attempts(&sid).await.unwrap().len(),
        2
    );
}

/// F: the registration commits but the answer is lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_f2_registration_answer_lost_no_duplicate_session() {
    let (h, p, cookie, wid) = proxied().await;
    p.lose("CREATE agent_session", Lose::Answer);
    let body = json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-f2-0001"});
    let (s, v) = post(&h, &cookie, "/sessions", body.clone()).await;
    println!(
        "R3 F2 lost: http={s} code={} hits={} spawns={}",
        v["error_code"],
        p.hits(),
        h.spawn_count()
    );
    assert_eq!((s, p.hits(), h.spawn_count()), (503, 1, 0));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (s, v) = post(&h, &cookie, "/sessions", body).await;
    assert_eq!(s, 200, "{v}");
    h.wait_session(&cookie, v["id"].as_str().unwrap(), "completed", 30)
        .await;
    let (_, l) = h.call(&cookie, "GET", "/sessions", None).await;
    assert_eq!(
        (l["sessions"].as_array().unwrap().len(), h.spawn_count()),
        (1, 1)
    );
}

/// G: the process runs, the acknowledgement is lost in either direction.
async fn ack_lost(what: Lose) {
    let (h, p, cookie, wid) = proxied().await;
    p.lose("SET executor_session_id=$esid", what);
    let body =
        json!({"workspace_id": wid, "prompt": "HOLD first", "client_request_id": "req-r3-g-00001"});
    let (s, v) = post(&h, &cookie, "/sessions", body.clone()).await;
    println!(
        "R3 G lost: http={s} code={} hits={} spawns={}",
        v["error_code"],
        p.hits(),
        h.spawn_count()
    );
    assert_eq!((s, p.hits(), h.spawn_count()), (502, 1, 1), "{v}");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (s, v) = post(&h, &cookie, "/sessions", body).await;
    assert_eq!(s, 200, "{v}");
    let sid = v["id"].as_str().unwrap().to_string();
    let run = h.wait_session(&cookie, &sid, "running", 30).await;
    let (s, f) = post(
        &h,
        &cookie,
        &format!("/sessions/{sid}/messages"),
        json!({"prompt": "x", "client_request_id": "req-r3-g-00002"}),
    )
    .await;
    println!(
        "R3 G follow-up: http={s} code={} bound={}",
        f["error_code"], run["attempts"][0]["executor_instance_id"]
    );
    assert_eq!((s, h.spawn_count()), (409, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_g1_ack_committed_answer_lost() {
    ack_lost(Lose::Answer).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_g2_ack_never_stored() {
    ack_lost(Lose::Request).await;
}

/// L: the database process is gone (connection refused), then comes back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_l1_database_gone_and_back() {
    let mut h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(
        &h,
        &cookie,
        "/sessions",
        json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-l1-0001"}),
    )
    .await;
    let sid = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;
    let (_, v) = post(
        &h,
        &cookie,
        &format!("/sessions/{sid}/messages"),
        json!({"prompt": "HOLD x", "client_request_id": "req-r3-l1-0002"}),
    )
    .await;
    assert!(v["id"].is_string(), "{v}");
    h.wait_session(&cookie, &sid, "running", 30).await;
    let mut db = h.surreal.take().unwrap();
    db.kill().await.unwrap();
    let password = json!({"principal": "owner", "password": OWNER_PASSWORD});
    let login = raw(h.port, "POST", "/auth/login", Some(&password), &[])
        .await
        .unwrap();
    let list = h.call(&cookie, "GET", "/sessions", None).await;
    let get = h
        .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
        .await;
    let fu = post(
        &h,
        &cookie,
        &format!("/sessions/{sid}/messages"),
        json!({"prompt": "y", "client_request_id": "req-r3-l1-0003"}),
    )
    .await;
    let me = h.call(&cookie, "GET", "/me", None).await;
    println!(
        "R3 L gone: login={} {} list={} {} get={} {} followup={} {} me={} {}",
        login.0, login.2, list.0, list.1, get.0, get.1, fu.0, fu.1, me.0, me.1
    );
    for s in [login.0, list.0, get.0, fu.0, me.0] {
        assert_eq!(s, 503);
    }
    let child = Command::new(surreal_bin())
        .args([
            "start",
            "--user",
            "root",
            "--pass",
            "e03-synthetic-pass",
            "--bind",
            &format!("127.0.0.1:{}", h.surreal_port),
            &format!("surrealkv://{}", h.state_dir.join("surreal-data").display()),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    h.surreal = Some(child);
    let t0 = Instant::now();
    let mut last;
    loop {
        last = h
            .call(&cookie, "GET", &format!("/sessions/{sid}"), None)
            .await;
        if last.0 == 200 || t0.elapsed() > Duration::from_secs(60) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    println!(
        "R3 L back after {:?}: http={} status={} attempts={} spawns={} body={}",
        t0.elapsed(),
        last.0,
        last.1["status"],
        last.1["attempts"].as_array().map_or(0, |a| a.len()),
        h.spawn_count(),
        if last.0 == 200 {
            Value::Null
        } else {
            last.1.clone()
        }
    );
    assert_eq!(
        (last.0, &last.1["status"], h.spawn_count()),
        (200, &json!("running"), 2)
    );
    let (s, f) = post(
        &h,
        &cookie,
        &format!("/sessions/{sid}/messages"),
        json!({"prompt": "z", "client_request_id": "req-r3-l1-0004"}),
    )
    .await;
    assert_eq!(s, 409, "{f}");
}

/// A: two follow-ups at the same instant, repeated.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r3_a1_two_simultaneous_followups_twelve_rounds() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(
        &h,
        &cookie,
        "/sessions",
        json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-a1-0001"}),
    )
    .await;
    let sid = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;
    let path = format!("/sessions/{sid}/messages");
    for n in 0..12u64 {
        let one =
            |k: &str| json!({"prompt": OK1, "client_request_id": format!("req-r3-a1-{k}{n:04}")});
        let (a, b) = tokio::join!(
            post(&h, &cookie, &path, one("a")),
            post(&h, &cookie, &path, one("b"))
        );
        let mut codes = [a.0, b.0];
        codes.sort();
        assert_eq!(codes, [201, 409], "round {n}: {a:?} {b:?}");
        let done = h.wait_session(&cookie, &sid, "completed", 30).await;
        assert_eq!(
            (
                done["attempts"].as_array().unwrap().len() as u64,
                h.spawn_count()
            ),
            (n + 2, n + 2)
        );
    }
    println!("R3 A1 rounds=12 spawns={}", h.spawn_count());
}

/// The browser goes away right after it sent the instruction (tab closed, network lost).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_m1_browser_disconnects_during_dispatch() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let mut seen = Vec::new();
    for (i, ms) in [0u64, 5, 15, 30, 45, 60, 80, 120].into_iter().enumerate() {
        let before = h.spawn_count();
        let body = json!({"workspace_id": wid, "prompt": OK1, "client_request_id": format!("req-r3-m1-{i:04}")});
        let text = body.to_string();
        let host = format!("127.0.0.1:{}", h.port);
        let req = format!("POST /sessions HTTP/1.1\r\nhost: {host}\r\norigin: http://{host}\r\nx-ahq-csrf: 1\r\ncookie: ahq_session={cookie}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{text}", text.len());
        let mut c = TcpStream::connect(("127.0.0.1", h.port)).await.unwrap();
        c.write_all(req.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(ms)).await;
        drop(c);
        tokio::time::sleep(Duration::from_secs(6)).await;
        // what the session list says when nobody opens the session
        let (_, l) = h.call(&cookie, "GET", "/sessions", None).await;
        let crid = format!("req-r3-m1-{i:04}");
        let j = journal(&h).await;
        let mut listed = "not registered".to_string();
        for s in l["sessions"].as_array().unwrap() {
            let a = j.list_attempts(s["id"].as_str().unwrap()).await.unwrap();
            if a[0].client_request_id == crid {
                listed = format!("{}/{}", s["status"].as_str().unwrap(), a[0].phase);
            }
        }
        let unattended = h.spawn_count() - before;
        let (s, v) = post(&h, &cookie, "/sessions", body).await;
        assert!([200, 201].contains(&s), "{v}");
        h.wait_session(&cookie, v["id"].as_str().unwrap(), "completed", 40)
            .await;
        assert_eq!(h.spawn_count() - before, 1, "one request, one process");
        seen.push(format!("{ms}ms: list={listed} spawned={unattended}"));
    }
    println!("R3 M1 {seen:#?}");
}

fn ppid_sid(pid: i32) -> String {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let f: Vec<&str> = s
        .rsplit(')')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    format!(
        "ppid={} session={}",
        f.get(1).unwrap_or(&"?"),
        f.get(3).unwrap_or(&"?")
    )
}

/// J: a background process started two seconds before the end, whose starting shell is gone.
async fn orphaned_background_process(cancel: bool) {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let prompt = if cancel {
        "DAEMON HOLD"
    } else {
        "DAEMON then finish"
    };
    let (_, v) = post(
        &h,
        &cookie,
        "/sessions",
        json!({"workspace_id": wid, "prompt": prompt, "client_request_id": "req-r3-orph-01"}),
    )
    .await;
    let sid = v["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    while heartbeat_len(&h) == 0 || !view(&h, &cookie, &sid).await["native_session_id"].is_string()
    {
        assert!(t0.elapsed() < Duration::from_secs(40));
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let tool = ws_pid(&h, "tool.pid").unwrap();
    let place = ppid_sid(tool);
    let v = if cancel {
        tokio::time::sleep(Duration::from_secs(3)).await;
        post(&h, &cookie, &format!("/sessions/{sid}/cancel"), json!({}))
            .await
            .1
    } else {
        tokio::time::sleep(Duration::from_secs(6)).await;
        view(&h, &cookie, &sid).await
    };
    let alive = pid_alive(tool);
    println!("R3 J cancel={cancel} {place} tool_alive_after={alive} status={} cancellation={} blocked={} report={}", v["status"], v["cancellation"], v["identity"]["new_execution_blocked"], v["attempts"][0]["report"]);
    unsafe { libc::kill(tool, libc::SIGKILL) };
    assert!(
        !alive || v["identity"]["new_execution_blocked"] == json!(true),
        "reported clean while a process of the attempt is alive"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_j1_cancel_with_orphaned_background_process() {
    orphaned_background_process(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_j2_completion_with_orphaned_background_process() {
    orphaned_background_process(false).await;
}

/// I/F: the Executor hangs longer than the "never dispatched" window while spawn requests are already
/// in its queue; when it wakes up, nothing may be called "never ran" if it does run.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r3_j3_executor_hangs_past_the_grace_window() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let pid = h.executor.as_ref().unwrap().id().unwrap() as i32;
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    for i in 0..12 {
        let text = json!({"workspace_id": wid, "prompt": "HOLD x", "client_request_id": format!("req-r3-j3-{i:04}")}).to_string();
        let host = format!("127.0.0.1:{}", h.port);
        let req = format!("POST /sessions HTTP/1.1\r\nhost: {host}\r\norigin: http://{host}\r\nx-ahq-csrf: 1\r\ncookie: ahq_session={cookie}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{text}", text.len());
        let mut c = TcpStream::connect(("127.0.0.1", h.port)).await.unwrap();
        c.write_all(req.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        drop(c); // the browser gives up: the handler and its in-memory dispatch lock are gone
    }
    tokio::time::sleep(Duration::from_secs(33)).await;
    let j = journal(&h).await;
    // E04.03: what waits is not among the open attempts any more; the question is about all of them.
    let mut open = Vec::new();
    for s in j.list_agent_sessions("owner").await.unwrap() {
        open.extend(j.list_attempts(&s.sid).await.unwrap());
    }
    let ids: Vec<String> = open.iter().map(|a| a.sid.clone()).collect();
    let phases: Vec<String> = open.iter().map(|a| a.phase.clone()).collect();
    let gets = async {
        futures_util::future::join_all(ids.iter().map(|sid| view(&h, &cookie, sid))).await
    };
    let wake = async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        unsafe { libc::kill(pid, libc::SIGCONT) };
    };
    let (views, ()) = tokio::join!(gets, wake);
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut end = Vec::new();
    for sid in &ids {
        end.push(
            view(&h, &cookie, sid).await["attempts"][0]["phase"]
                .as_str()
                .unwrap()
                .to_string(),
        );
    }
    println!(
        "R3 J3 queued={} before={phases:?} first_view={:?} end={end:?} spawns={}",
        ids.len(),
        views
            .iter()
            .map(|v| v["attempts"][0]["phase"].clone())
            .collect::<Vec<_>>(),
        h.spawn_count()
    );
    let failed = end.iter().filter(|p| *p == "FAILED").count() as u64;
    let waiting = end.iter().filter(|p| *p == "QUEUED").count() as u64;
    assert_eq!(
        h.spawn_count() + failed + waiting,
        ids.len() as u64,
        "an attempt was called never-ran although it was spawned"
    );
}

/// A reader polls while follow-ups are opened: does one answer ever say "completed" about a session
/// whose newest attempt has just started?
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn r3_n1_session_view_is_one_snapshot() {
    let h = Harness::start_with("server").await;
    let cookie = h.login().await;
    let wid = h.register_workspace(&cookie, "e03-ws").await;
    let (_, v) = post(
        &h,
        &cookie,
        "/sessions",
        json!({"workspace_id": wid, "prompt": OK1, "client_request_id": "req-r3-n1-0001"}),
    )
    .await;
    let sid = v["id"].as_str().unwrap().to_string();
    h.wait_session(&cookie, &sid, "completed", 30).await;
    let (mut torn, mut reads) = (Vec::new(), 0);
    for n in 0..8u64 {
        let path = format!("/sessions/{sid}/messages");
        let open = post(
            &h,
            &cookie,
            &path,
            json!({"prompt": OK1, "client_request_id": format!("req-r3-n1-f{n:04}")}),
        );
        let one = || async {
            let mut seen = Vec::new();
            for _ in 0..40 {
                let v = view(&h, &cookie, &sid).await;
                let last = v["attempts"].as_array().unwrap().last().unwrap().clone();
                if v["status"] == json!("completed") && last["terminal"] == json!(false) {
                    seen.push(format!(
                        "status={} attempt {} {} rev={}",
                        v["status"], last["attempt_no"], last["phase"], v["registry_rev"]
                    ));
                }
            }
            seen
        };
        let poll = futures_util::future::join_all((0..10).map(|_| one()));
        let ((s, f), seen) = tokio::join!(open, poll);
        assert_eq!(s, 201, "{f}");
        reads += 400;
        torn.extend(seen.into_iter().flatten());
        let t0 = Instant::now();
        while view(&h, &cookie, &sid).await["attempts"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["terminal"]
            != json!(true)
        {
            assert!(t0.elapsed() < Duration::from_secs(30));
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    println!("R3 N1 reads={reads} torn={} {torn:#?}", torn.len());
    assert!(torn.is_empty(), "one answer mixes two registry revisions");
}
