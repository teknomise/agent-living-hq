// Harness of the session tests: real SurrealDB, Executor and Control Plane, fake runtime.
// Shared by `sessions.rs` and `commands.rs` with `include!`.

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
VERSION = os.environ.get('FAKE_OC_VERSION', 'fake')
# OpenCode 2.5.1 prints `v2.5.1` here and `2.5.1` at /api/info.
if '--version' in sys.argv: print('v' + VERSION); sys.exit(0)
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
    # E04.10: which model answers, and the failures a provider can report. MODEL=name is kept.
    named = re.search(r'MODEL=([a-z]+)', prompt)
    if named: change(lambda d: d[sid].update(model=named.group(1)))
    failed = re.search(r'PFAIL:([a-z-]+)(?::([0-9]+))?', prompt)
    if failed:
        said = re.search(r'PMSG=([a-z0-9-]+)', prompt)
        err = {'type': 'provider.' + failed.group(1), 'message': 'synthetic ' + (said.group(1) if said else failed.group(1)), 'status': 429}
        if failed.group(2): err['retryAfterMs'] = int(failed.group(2))
        emit(sid, 'session.step.failed', {'error': err})
        change(lambda d: (d[sid]['time'].update(idle=int(time.time() * 1000)), d[sid].update(outcome='failed')))
        emit(sid, 'session.execution.failed', {'error': err})
        return
    # The runtime waits by itself and will try again: it stays busy.
    retrying = re.search(r'PRETRY:([0-9]+)', prompt)
    if retrying:
        wait = int(retrying.group(1))
        err = {'type': 'provider.rate-limit', 'message': 'synthetic rate-limit', 'status': 429, 'retryAfterMs': wait}
        emit(sid, 'session.retry.scheduled', {'attempt': 2, 'at': int(time.time() * 1000) + wait, 'error': err})
        for _ in range(1200):
            if sid in interrupted: break
            time.sleep(0.1)
        return
    m = re.search(r'Create ([A-Za-z0-9_.]+) containing exactly ([A-Za-z0-9_]+)\.', prompt)
    # R4: a tool, as a shell tool of a runtime starts it. DETACH: in its own session, as the real
    # runtime does. DAEMON: `command &`, whose shell ends at once, so its parent is gone.
    beat = 'while true; do date +%s%N >> heartbeat.log; sleep 0.1; done'
    quiet = dict(stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if 'TOOL' in prompt:
        # STUBBORN (E04.02): it does not listen to SIGTERM either.
        deaf = "trap '' HUP TERM; " if 'STUBBORN' in prompt else "trap '' HUP; "
        t = subprocess.Popen(['bash', '-c', deaf + beat], start_new_session='DETACH' in prompt, **quiet)
        open('tool.pid', 'w').write(str(t.pid))
    if 'DAEMON' in prompt:
        subprocess.run(['bash', '-c', 'bash -c "%s" & echo $! > tool.pid' % beat], start_new_session=True, **quiet)
        time.sleep(0.5)
    # E05.03: USE:name[:command words] is a tool in the events of the runtime; DONE ends it.
    use = re.search(r'USE:([a-z_]+)(?::([a-z0-9 _-]+))?', prompt)
    if use:
        emit(sid, 'session.tool.input.started', {'id': 'tu1', 'name': use.group(1)})
        given = {'command': use.group(2).strip()} if use.group(2) else {'path': 'x'}
        emit(sid, 'session.tool.called', {'id': 'tu1', 'input': given})
        if 'DONE' in prompt: emit(sid, 'session.tool.success', {'id': 'tu1', 'content': []})
    if 'HOLD' in prompt:
        emit(sid, 'session.text.delta', {'delta': 'holding'})
        for _ in range(1200):
            if sid in interrupted: break
            time.sleep(0.1)
        return
    if 'ASK' in prompt and m:
        def ask(target):
            rid = 'per_' + secrets.token_hex(6)
            req = {'id': rid, 'sessionID': sid, 'action': 'edit', 'resources': [target], 'save': ['*'], 'metadata': {}}
            pending[rid] = {'req': req, 'decision': None, 'prompt': prompt}
            emit(sid, 'permission.asked', req)
            return rid
        # PAIR: a second request while the first one is still open.
        waiting = [ask(m.group(1))] + ([ask('OTHER.txt')] if 'PAIR' in prompt else [])
        # DROPASK: the runtime gives up on its own request and keeps working.
        if 'DROPASK' in prompt:
            time.sleep(2)
            for rid in waiting: pending.pop(rid, None)
            for _ in range(1200):
                if sid in interrupted: break
                time.sleep(0.1)
            return
        answers = []
        for _ in range(1200):
            for rid in list(waiting):
                if pending[rid]['decision']:
                    decision = pending.pop(rid)['decision']
                    waiting.remove(rid); answers.append(decision)
                    emit(sid, 'permission.replied', {'requestID': rid, 'reply': decision})
            if not waiting or sid in interrupted: break
            time.sleep(0.05)
        if sid in interrupted: return
        # SLOW (E05.03): it goes on working for a while after the answer.
        if 'SLOW' in prompt: time.sleep(5)
        if 'reject' in answers:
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
        if p == '/api/info': return self.send(200, {'version': VERSION})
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
                return self.send(200, {'data': [{'type': 'idle'}, {'type': 'assistant', 'model': {'id': d[sid].get('model', 'fake-model'), 'providerID': 'fake'}}]})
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
                # E04.06: a slow answer; an answer lost before / after the reply was applied.
                how = pending[rid]['prompt']
                if 'SLOWREPLY' in how: time.sleep(1.5)
                if 'DEAFREPLY' in how and not pending[rid].get('deaf'):
                    pending[rid]['deaf'] = True; log('unheard ' + rid); return
                if 'LOSTREPLY' in how:
                    log('reply ' + rid + ' ' + b.get('decision', '')); pending[rid]['decision'] = b.get('decision'); return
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
    /// Extra settings of the Executor, from its next start on. The suites from before E04.02 run
    /// several harmless fake runtimes at once and say so here.
    executor_env: Vec<(&'static str, String)>,
    /// Extra settings of the Control Plane, from its next start on.
    server_env: Vec<(&'static str, String)>,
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
            // Small shares: tests that open many sessions side by side are not about capacity.
            executor_env: vec![
                ("AHQ_UNSAFE_CONCURRENT_NATIVE", "1".into()),
                ("AHQ_ATTEMPT_CPU_MILLI", "10".into()),
                ("AHQ_ATTEMPT_MEMORY_MB", "16".into()),
                ("AHQ_ATTEMPT_PIDS", "8".into()),
                ("AHQ_MIN_FREE_DISK_MB", "256".into()),
            ],
            server_env: Vec::new(),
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
            .envs(self.executor_env.iter().map(|(k, v)| (*k, v.as_str())))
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
            // Each harness keeps its own: one test must not see the logouts of another.
            .env("AHQ_STATE_DIR", self.state_dir.join("cp"))
            .envs(self.server_env.iter().map(|(k, v)| (*k, v.as_str())))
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
                let log = self.dir.join(format!("server-{port}.log"));
                let said = std::fs::read_to_string(log).unwrap_or_default();
                panic!("server exited during startup: {said}");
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

fn oc_log(h: &Harness) -> String {
    oc_log_of(h, "e03-ws")
}

fn oc_log_of(h: &Harness, ws: &str) -> String {
    std::fs::read_to_string(h.workspace_root.join(ws).join(".fake-oc.log")).unwrap_or_default()
}
