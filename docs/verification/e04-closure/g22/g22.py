# G22 baseline: the Control Plane, the Executor and the database of Agent HQ, measured inside one
# disposable container, one native execution at a time. MODE=fixture: a deterministic fake runtime.
# MODE=real: OpenCode 2.5.1 on its free route, a few samples only.
import base64, hashlib, json, os, shutil, signal, socket, statistics, struct, subprocess, sys, threading, time
import urllib.error, urllib.request

MODE = os.environ.get('MODE', 'fixture')
SMALL = os.environ.get('SMALL') == '1'
N_ONE, N_ASK, N_RESTART, N_QUEUE, N_RUN, N_READ, N_REC = (4, 3, 2, 8, 4, 10, 2) if SMALL else (100, 40, 20, 100, 40, 200, 20)

def say(what):
    print(f'G22-AT {what} {time.strftime("%H:%M:%S")}', flush=True)

def kind(e):
    return e['payload'].get('native_type') if e['event_type'] == 'opencode.event' else e['event_type']
W = '/work'
BIN = '/bin2'
PORT = 18080
BASE = f'http://127.0.0.1:{PORT}'
OUT = {'mode': MODE, 'metrics': {}, 'resources': {}, 'growth': {}, 'notes': []}
CK = os.sysconf('SC_CLK_TCK')
PROC = {}

def now_ms():
    return time.time() * 1000

def add(name, value):
    OUT['metrics'].setdefault(name, []).append(value)

def stats(values):
    v = sorted(values)
    n = len(v)
    def pct(p):
        k = (n - 1) * p / 100
        lo, hi = int(k), min(int(k) + 1, n - 1)
        return round(v[lo] + (v[hi] - v[lo]) * (k - lo), 1)
    r = {'n': n, 'min': round(v[0], 1), 'p50': pct(50), 'max': round(v[-1], 1)}
    if n >= 20:
        r['p95'] = pct(95)
    if n >= 100:
        r['p99'] = pct(99)
    return r

ENV = dict(os.environ, HOME=f'{W}/home', POC01_SOCKET_DIR=f'{W}/ipc', POC01_CP_IDENTITY_FILE=f'{W}/state/cp.identity')
CP_ENV = dict(ENV, POC01_HTTP_PORT=str(PORT), AHQ_SURREAL_URL='ws://127.0.0.1:18002', AHQ_SURREAL_NS='g22',
              AHQ_SURREAL_DB='g22', AHQ_SURREAL_USER='root', AHQ_SURREAL_PASS='g22-synthetic',
              AHQ_WORKSPACE_ROOT=f'{W}/ws', AHQ_INITIAL_OWNER_PASSWORD='g22-synthetic-owner-pass',
              AHQ_INITIAL_OWNER_PRINCIPAL='owner')
EX_ENV = dict(ENV, POC01_LEDGER_PATH=f'{W}/state/ledger.jsonl', POC01_EXTERNAL_EPOCH_PATH=f'{W}/state/epoch.txt',
              POC01_FIXTURE_BIN=f'{BIN}/agent-hq-server', POC01_SPAWN_COUNT_FILE=f'{W}/state/spawn-count.txt',
              POC01_ALLOW_UNVERIFIED_CGROUP='1', POC07_SPOOL_DIR=f'{W}/state/spool', POC01_READY_FILE=f'{W}/state/ex.ready',
              AHQ_OPENCODE_BIN=f'{BIN}/' + ('fake-oc-server.py' if MODE == 'fixture' else 'opencode'),
              POC03_WORKSPACE_ROOT=f'{W}/ws', AHQ_MIN_FREE_DISK_MB='256', FAKE_OC_VERSION='2.5.1')

def spawn(name, cmd, env):
    log = open(f'{W}/state/{name}.log', 'ab')
    PROC[name] = subprocess.Popen(cmd, env=env, cwd=W, stdout=log, stderr=log)

def stop(name, sig=signal.SIGKILL):
    p = PROC.pop(name, None)
    if p:
        p.send_signal(sig)
        p.wait(timeout=60)

def wait(what, fn, limit=60, step=0.01):
    end = time.time() + limit
    while time.time() < end:
        v = fn()
        if v:
            return v
        time.sleep(step)
    raise RuntimeError('timeout: ' + what)

COOKIE = ['']

def call(method, path, body=None, raw=False):
    headers = {'content-type': 'application/json', 'x-ahq-csrf': '1'}
    if COOKIE[0]:
        headers['cookie'] = COOKIE[0]
    req = urllib.request.Request(BASE + path, method=method, headers=headers,
                                 data=None if body is None else json.dumps(body).encode())
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            data, status, got = r.read(), r.status, r.headers
    except urllib.error.HTTPError as e:
        data, status, got = e.read(), e.code, e.headers
    ms = (time.perf_counter() - t0) * 1000
    if got.get('set-cookie'):
        COOKIE[0] = got['set-cookie'].split(';')[0]
    return status, json.loads(data or b'null'), ms, len(data)

def healthy():
    try:
        return call('GET', '/healthz')[0] == 200
    except Exception:
        return False

def start_cp():
    t0 = time.perf_counter()
    spawn('server', [f'{BIN}/agent-hq-server'], CP_ENV)
    wait('control plane', healthy, 90, 0.005)
    return (time.perf_counter() - t0) * 1000

def start_executor():
    if os.path.exists(f'{W}/state/ex.ready'):
        os.remove(f'{W}/state/ex.ready')
    t0 = time.perf_counter()
    spawn('executor', [f'{BIN}/agent-hq-executor'], EX_ENV)
    wait('executor', lambda: os.path.exists(f'{W}/state/ex.ready'), 90, 0.005)
    return (time.perf_counter() - t0) * 1000

def executor_seen():
    s, v, _, _ = call('GET', '/executor/status')
    return s == 200 and v.get('state') == 'responsive'

class Stream:
    """A minimal WebSocket client for /ws."""
    def __init__(self, execution, after=0):
        self.t0 = time.perf_counter()
        self.s = socket.create_connection(('127.0.0.1', PORT), timeout=30)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall((f'GET /ws?session_id={execution}&after_seq={after}&generation=1 HTTP/1.1\r\n'
                        f'Host: 127.0.0.1:{PORT}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n'
                        f'Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n'
                        f'Origin: {BASE}\r\nCookie: {COOKIE[0]}\r\n\r\n').encode())
        self.buf = b''
        while b'\r\n\r\n' not in self.buf:
            self.buf += self.s.recv(4096)
        head, self.buf = self.buf.split(b'\r\n\r\n', 1)
        if b' 101 ' not in head.split(b'\r\n')[0]:
            raise RuntimeError(head.split(b'\r\n')[0].decode())

    def need(self, n):
        while len(self.buf) < n:
            d = self.s.recv(65536)
            if not d:
                raise RuntimeError('closed')
            self.buf += d
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def next(self):
        while True:
            b1, b2 = self.need(2)
            n = b2 & 127
            if n == 126:
                n = struct.unpack('>H', self.need(2))[0]
            elif n == 127:
                n = struct.unpack('>Q', self.need(8))[0]
            data = self.need(n)
            if b1 & 15 == 1:
                return json.loads(data)

    def close(self):
        self.s.close()

WS = {}
SIDS = []

def create(ws, prompt, tag):
    body = {'workspace_id': WS[ws], 'prompt': prompt, 'client_request_id': tag}
    s, v, ms, _ = call('POST', '/sessions', body)
    if s not in (200, 201, 202):
        raise RuntimeError(f'create {s} {v}')
    SIDS.append(v['id'])
    return v['id'], s, ms, v

def view(sid):
    return call('GET', f'/sessions/{sid}')[1]

def status_is(sid, *want):
    def check():
        v = view(sid)
        return v if v['status'] in want else None
    return wait(f'{sid} {want}', check, 120, 0.02)

def events_of(execution):
    """Every event of a finished execution, as the Executor wrote it to its spool."""
    for name in os.listdir(f'{W}/state/spool'):
        if execution in name:
            return [json.loads(line) for line in open(f'{W}/state/spool/{name}') if line.strip()]
    raise RuntimeError('no spool for ' + execution)

def timing_of(events, t0):
    by = {}
    for e in events:
        by.setdefault(kind(e), e['source_time_ms'])
    first = min((e['source_time_ms'] for e in events), default=None)
    if first:
        add('first_event_ms', first - t0)
    accepted = next((t for k, t in by.items() if k.endswith('prompt_accepted')), None)
    if accepted:
        add('request_to_instruction_accepted_ms', accepted - t0)
        deltas = [e['source_time_ms'] for e in events
                  if e['source_time_ms'] >= accepted and ('delta' in kind(e) or 'tool' in kind(e))]
        if deltas:
            add('runtime_and_model_first_output_ms', min(deltas) - accepted)

def cpu_s(pid):
    f = open(f'/proc/{pid}/stat').read().rsplit(')', 1)[1].split()
    return (int(f[11]) + int(f[12])) / CK

def rss_mb(pid):
    for line in open(f'/proc/{pid}/status'):
        if line.startswith('VmRSS:'):
            return int(line.split()[1]) / 1024
    return 0

def sample_while(label, fn, seconds=None):
    pids = {k: p.pid for k, p in PROC.items()}
    stop_flag = threading.Event()
    rss = {k: [] for k in pids}
    def run():
        while not stop_flag.wait(0.5):
            for k, pid in pids.items():
                try:
                    rss[k].append(rss_mb(pid))
                except OSError:
                    pass
    before = {k: cpu_s(pid) for k, pid in pids.items()}
    t0 = time.time()
    th = threading.Thread(target=run)
    th.start()
    if seconds:
        time.sleep(seconds)
    else:
        fn()
    wall = time.time() - t0
    stop_flag.set()
    th.join()
    OUT['resources'][label] = {'seconds': round(wall, 1), **{
        k: {'cpu_percent_of_one_core': round(100 * (cpu_s(pid) - before[k]) / wall, 2),
            'rss_mb_mean': round(statistics.mean(rss[k]), 1) if rss[k] else None,
            'rss_mb_max': round(max(rss[k]), 1) if rss[k] else None} for k, pid in pids.items()}}

def size_of(path):
    total = 0
    for root, _, files in os.walk(path):
        for f in files:
            try:
                total += os.path.getsize(os.path.join(root, f))
            except OSError:
                pass
    return total

def disk():
    spool = size_of(f'{W}/state/spool')
    ledger = os.path.getsize(f'{W}/state/ledger.jsonl') if os.path.exists(f'{W}/state/ledger.jsonl') else 0
    return {'database_bytes': size_of(f'{W}/state/db'), 'spool_bytes': spool, 'executor_ledger_bytes': ledger}

def approve(sid):
    v = wait('a permission', lambda: (view(sid).get('pending_permissions') or [None])[0], 120, 0.02)
    s, a, ms, _ = call('POST', f'/sessions/{sid}/permissions/{v["id"]}/reply', {'decision': 'once'})
    if s not in (200, 202):
        raise RuntimeError(f'reply {s} {a}')
    t0 = time.perf_counter()
    add('permission_reply_request_ms', ms)
    wait('the request is gone', lambda: not view(sid).get('pending_permissions'), 60, 0.01)
    add('permission_reply_to_applied_ms', ms + (time.perf_counter() - t0) * 1000)

def watch_request(sid, v):
    """Live: how long after the runtime asked does the stream, and the attention list, say so."""
    execution = wait('an execution', lambda: (view(sid).get('attempts') or [{}])[-1].get('executor_session_id'), 60)
    st = Stream(execution)
    asked = None
    end = time.time() + 60
    while asked is None:
        if time.time() > end:
            raise RuntimeError('no permission event on the stream')
        f = st.next()
        if f.get('kind') == 'event' and str(kind(f['event'])).endswith('permission.asked'):
            got = now_ms()
            asked = f['event']['source_time_ms']
            add('request_event_to_stream_client_ms', got - asked)
    st.close()
    wait('in the list', lambda: any(i['session_id'] == sid and i['active'] for i in call('GET', '/attention')[1]['items']), 60, 0.01)
    add('request_event_to_attention_list_ms', now_ms() - asked)

def one_execution(tag, ws, prompt, ask):
    t0 = now_ms()
    sid, status, ms, v = create(ws, prompt, tag)
    add('create_session_request_ms', ms)
    if ask:
        watch_request(sid, v)
        approve(sid)
    v = status_is(sid, 'completed', 'failed')
    if v['status'] != 'completed':
        raise RuntimeError(f'{tag} ended {v["status"]}')
    add('session_whole_ms', now_ms() - t0)
    time.sleep(0.05)
    timing_of(events_of(v['attempts'][-1]['executor_session_id']), t0)
    return sid

def main():
    for d in ('home', 'state/spool', 'ipc', 'ws/a', 'ws/b'):
        os.makedirs(f'{W}/{d}', exist_ok=True)
    spawn('surreal', [f'{BIN}/surreal', 'start', '--user', 'root', '--pass', 'g22-synthetic', '--bind', '127.0.0.1:18002',
                      f'surrealkv://{W}/state/db'], ENV)
    wait('database', lambda: socket.socket().connect_ex(('127.0.0.1', 18002)) == 0, 60, 0.1)
    time.sleep(2)
    OUT['first_start'] = {'control_plane_ms': round(start_cp(), 1), 'executor_ms': round(start_executor(), 1)}
    s, v, _, _ = call('POST', '/auth/login', {'principal': 'owner', 'password': 'g22-synthetic-owner-pass'})
    assert s == 200, v
    for name in ('a', 'b'):
        s, v, _, _ = call('POST', '/workspaces', {'name': name})
        assert s in (200, 201), v
        WS[name] = v['id']
    wait('executor seen', executor_seen, 60)
    time.sleep(3)
    runtime = call('GET', '/executor/status')[1].get('runtime')
    OUT['runtime'] = runtime

    if MODE == 'real':
        for i in range(6):
            prompt = f'Use the shell tool to run exactly this command and nothing else: echo G{i} > g{i}.txt'
            one_execution(f'g22-real-{i:04d}', 'a', prompt, True)
            time.sleep(3)
        finish()
        return

    say('idle')
    sample_while('idle', None, 5 if SMALL else 60)
    start_disk = disk()

    say('restarts')
    # Restarts, with nothing running.
    for _ in range(N_RESTART):
        stop('server')
        add('control_plane_start_ms', start_cp())
    for _ in range(N_RESTART):
        stop('executor', signal.SIGTERM)
        add('executor_start_ms', start_executor())
    wait('executor seen', executor_seen, 60)

    def load():
        for i in range(N_ONE):
            one_execution(f'g22-one-{i:04d}', 'a', f'Create F{i}.txt containing exactly OK_{i}.', False)
        for i in range(N_ASK):
            one_execution(f'g22-ask-{i:04d}', 'b', f'ASK Create P{i}.txt containing exactly OK_{i}.', True)
    say('load')
    sample_while('active', load)
    say('queue')
    used = disk()
    done = len(SIDS)
    OUT['growth'] = {'sessions': done, 'start': start_disk, 'end': used,
                     'bytes_per_session': {k: round((used[k] - start_disk[k]) / done) for k in used}}

    # A line behind one that holds the slot, then the whole line runs by itself.
    holder, *_ = create('a', 'HOLD', 'g22-hold-0001')
    status_is(holder, 'running')
    queued = []
    for i in range(N_QUEUE):
        sid, status, ms, v = create('a', f'Create Q{i}.txt containing exactly OK_{i}.', f'g22-queue-{i:04d}')
        assert v['status'] == 'queued', v['status']
        add('queue_admission_request_ms', ms)
        queued.append(sid)
    for sid in queued[N_RUN:]:
        call('POST', f'/sessions/{sid}/cancel', {})
    call('POST', f'/sessions/{holder}/cancel', {})
    status_is(holder, 'cancelled', 'cancel_unverified')
    for sid in queued[:N_RUN]:
        status_is(sid, 'completed')
    spans = sorted((a['started_ms'], a['ended_ms']) for sid in queued[:N_RUN] for a in view(sid)['attempts'])
    for (_, ended), (started, _) in zip(spans, spans[1:]):
        if ended:
            add('dispatch_after_slot_free_ms', started - ended)

    say('reads')
    for i in range(N_READ):
        s, v, ms, size = call('GET', '/sessions')
        add('session_list_ms', ms)
    OUT['session_list'] = {'sessions': len(v['sessions']), 'response_bytes': size}
    for i in range(N_READ):
        s, v, ms, size = call('GET', f'/sessions/{SIDS[i % len(SIDS)]}')
        add('session_view_ms', ms)
    for i in range(N_READ // 2):
        s, v, ms, size = call('GET', f'/sessions/{SIDS[i % len(SIDS)]}/continuity')
        add('continuity_view_ms', ms)

    execution = view(SIDS[0])['attempts'][-1]['executor_session_id']
    say('reconnect')
    for _ in range(N_READ // 2):
        st = Stream(execution)
        st.next()
        add('websocket_reconnect_to_first_frame_ms', (time.perf_counter() - st.t0) * 1000)
        st.close()

    # A restart of the Control Plane while something asks and three wait.
    asking, *_ = create('a', 'ASK Create R.txt containing exactly OK.', 'g22-rec-0000')
    wait('asking', lambda: view(asking).get('pending_permissions'), 60)
    for i in range(3):
        create('a', f'Create R{i}.txt containing exactly OK_{i}.', f'g22-rec-{i + 1:04d}')
    say('recovery')
    for _ in range(N_REC):
        stop('server')
        t0 = time.perf_counter()
        add('recovery_healthz_ms', start_cp())
        wait('the request is offered again', lambda: view(asking).get('pending_permissions'), 60, 0.01)
        add('recovery_request_offered_again_ms', (time.perf_counter() - t0) * 1000)
    approve(asking)
    for sid in SIDS[-4:]:
        status_is(sid, 'completed')
    time.sleep(5)
    sample_while('idle_after', None, 5 if SMALL else 60)
    finish()

def finish():
    OUT['summary'] = {k: stats(v) for k, v in sorted(OUT.pop('metrics').items())}
    print('G22-JSON ' + json.dumps(OUT), flush=True)

try:
    main()
except Exception as e:
    print('G22-ERROR', repr(e))
    print('G22-PARTIAL ' + json.dumps({k: stats(v) for k, v in OUT['metrics'].items()} if 'metrics' in OUT else {}))
    for n in ('server', 'executor'):
        try:
            print(open(f'{W}/state/{n}.log').read()[-2500:])
        except OSError:
            pass
    sys.exit(1)
finally:
    for n in ('executor', 'server', 'surreal'):
        try:
            stop(n)
        except Exception:
            pass
