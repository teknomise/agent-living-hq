#!/usr/bin/env python3
# E05 Batch 5.2: runs inside the disposable stack (e05-batch-02-1/tests/stack-real.sh) and talks to
# the Control Plane as a page would. `client.py real` needs the free route of the real runtime;
# `client.py perf` is for the fake runtime. Standard library only; all data is synthetic.
import base64, json, os, socket, struct, sys, threading, time, urllib.request, urllib.error

HOST = '127.0.0.1:18080'
API = 'http://%s' % HOST
COOKIE = ''

def call(method, path, body=None):
    headers = {'content-type': 'application/json', 'x-ahq-csrf': '1', 'origin': 'http://' + HOST}
    if COOKIE: headers['cookie'] = COOKIE
    req = urllib.request.Request(API + path, method=method, headers=headers,
                                 data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.status, json.loads(r.read() or b'null'), r.headers
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b'null'), e.headers

def login():
    global COOKIE
    s, v, h = call('POST', '/auth/login', {'principal': 'owner', 'password': 'r4-synthetic-owner-pass'})
    assert s == 200, v
    COOKIE = h['set-cookie'].split(';')[0]

def workspace():
    s, v, _ = call('POST', '/workspaces', {'name': 'e07-ws'})
    assert s in (200, 201), v
    return v.get('id') or v['workspace_id']

def create(wid, prompt, n):
    s, v, _ = call('POST', '/sessions', {'workspace_id': wid, 'prompt': prompt, 'client_request_id': 'req-52-%06d-%d' % (n, os.getpid())})
    assert s in (200, 201, 202), v
    return v['id']

def session(sid):
    return call('GET', '/sessions/' + sid)[1]

def attempt(sid):
    for _ in range(600):
        a = (session(sid).get('attempts') or [{}])[-1]
        if a.get('executor_session_id'): return a
        time.sleep(0.05)
    raise SystemExit('never dispatched')

class Viewer:
    """A WebSocket on the terminal; `frames` holds (arrival ms, frame)."""
    def __init__(self, sid, aid, after=0, reading=True):
        host, port = HOST.split(':')
        self.s = socket.create_connection((host, int(port)), timeout=60)
        key = base64.b64encode(os.urandom(16)).decode()
        path = '/ws/terminal?session_id=%s&attempt_id=%s&after=%d&principal=owner' % (sid, aid, after)
        self.s.sendall(('GET %s HTTP/1.1\r\nHost: %s\r\nOrigin: http://%s\r\nCookie: %s\r\nUpgrade: websocket\r\n'
                        'Connection: Upgrade\r\nSec-WebSocket-Key: %s\r\nSec-WebSocket-Version: 13\r\n\r\n'
                        % (path, HOST, HOST, COOKIE, key)).encode())
        buf = b''
        while b'\r\n\r\n' not in buf: buf += self.s.recv(1)
        assert b' 101 ' in buf.split(b'\r\n')[0], buf[:200]
        self.frames, self.bytes, self.done = [], 0, threading.Event()
        if reading: threading.Thread(target=self.read, daemon=True).start()

    def take(self, n):
        out = b''
        while len(out) < n:
            d = self.s.recv(n - len(out))
            if not d: raise OSError('closed')
            out += d
        return out

    def read(self):
        try:
            while True:
                head = self.take(2)
                op, n = head[0] & 15, head[1] & 127
                if n == 126: n = struct.unpack('>H', self.take(2))[0]
                elif n == 127: n = struct.unpack('>Q', self.take(8))[0]
                body = self.take(n)
                if op == 8: break
                if op == 1:
                    self.bytes += n
                    self.frames.append((int(time.time() * 1000), json.loads(body)))
        except (OSError, ValueError): pass
        self.done.set()

    def close(self):
        try:
            mask = os.urandom(4)
            self.s.sendall(bytes([0x88, 0x80]) + mask)
            self.s.close()
        except OSError: pass

    def records(self):
        return [r for _, f in self.frames for r in f.get('records', [])]

def read_all(sid, aid):
    after, out, last = 0, [], None
    while True:
        s, v, _ = call('GET', '/sessions/%s/attempts/%s/terminal?after=%d' % (sid, aid, after))
        assert s == 200, v
        out += v['records']; after = v['next_after']; last = v
        if v['state'] != 'live' and not v['has_more']: return out, last
        time.sleep(0.2)

def approve(sid, stop):
    """Answers what the runtime asks, once each."""
    seen = set()
    while not stop.is_set():
        for p in session(sid).get('pending_permissions') or []:
            if p['id'] not in seen:
                seen.add(p['id'])
                call('POST', '/sessions/%s/permissions/%s/reply' % (sid, p['id']), {'decision': 'once'})
        time.sleep(0.3)

def text(records):
    return ''.join(r.get('text', '') for r in records if r['kind'] == 'output')

def wait_end(sid, secs=180):
    end = time.time() + secs
    while time.time() < end:
        v = session(sid)
        if v['status'] in ('completed', 'failed', 'cancelled', 'unknown'): return v
        time.sleep(0.5)
    return session(sid)

def pid(name):
    for p in os.listdir('/proc'):
        if p.isdigit():
            try:
                if open('/proc/%s/cmdline' % p, 'rb').read().split(b'\0')[0].endswith(name.encode()): return int(p)
            except OSError: pass

def usage(p):
    stat = open('/proc/%d/stat' % p).read().rsplit(')', 1)[1].split()
    cpu = (int(stat[11]) + int(stat[12])) * 1000 // os.sysconf('SC_CLK_TCK')
    rss = next(int(l.split()[1]) for l in open('/proc/%d/status' % p) if l.startswith('VmRSS'))
    return {'cpu_ms': cpu, 'rss_kb': rss, 'fds': len(os.listdir('/proc/%d/fd' % p))}

def size(path):
    total = 0
    for root, _, files in os.walk(path):
        for f in files:
            try: total += os.path.getsize(os.path.join(root, f))
            except OSError: pass
    return total

def percentile(values, p):
    values = sorted(values)
    return values[min(len(values) - 1, int(len(values) * p))] if values else None

def real():
    login(); wid = workspace()
    command = 'for i in 1 2 3 4 5 6; do echo "STEP-$i $(date +%s%3N)"; sleep 2; done; echo ERR-LINE 1>&2'
    before = call('GET', '/sessions')[1]
    sid = create(wid, 'Use the shell tool once. Run exactly this command and nothing else, then reply OK: ' + command, 1)
    stop = threading.Event()
    threading.Thread(target=approve, args=(sid, stop), daemon=True).start()
    a = attempt(sid)
    v1 = Viewer(sid, a['attempt_id'])
    v2 = Viewer(sid, a['attempt_id'])
    ended = wait_end(sid)
    stop.set(); v1.done.wait(20); v2.done.wait(20)
    records, last = read_all(sid, a['attempt_id'])
    failure = (ended.get('lifecycle') or {}).get('failure') or ended.get('provider')
    if 'STEP-1' not in text(records):
        print(json.dumps({'result': 'BLOCKED', 'status': ended['status'], 'failure': failure})); return
    # Printed by the command itself, so it is the clock of the machine that ran it.
    printed = {l.split()[0]: int(l.split()[1]) for l in text(records).splitlines() if l.startswith('STEP-')}
    kept, arrived = {}, {}
    for r in records:
        for l in r.get('text', '').splitlines():
            if l.startswith('STEP-'): kept[l.split()[0]] = r['at_ms']
    for at, f in v1.frames:
        for r in f.get('records', []):
            for l in r.get('text', '').splitlines():
                if l.startswith('STEP-'): arrived.setdefault(l.split()[0], at)
    # What the runtime itself reported as the result of the tool, from the events of the attempt.
    final = ''
    for line in (session(sid)['attempts'][-1].get('output') or '').splitlines():
        try: e = json.loads(line)
        except ValueError: continue
        if e.get('type') == 'session.tool.success':
            final += ''.join(c.get('text', '') for c in e['data'].get('content', []))
    print(json.dumps({
        'result': 'RAN', 'status': ended['status'], 'runtime': ended.get('model'),
        'terminal_state': last['state'],
        'text': text(records),
        'same_as_final_result_of_runtime': text(records).strip() == final.strip(),
        'viewers_equal': v1.records() == v2.records(),
        'viewer_equals_snapshot': v1.records() == records,
        'first_line_before_command_ended': arrived.get('STEP-1', 0) < printed.get('STEP-6', 0),
        'printed_to_executor_ms': {k: kept[k] - printed[k] for k in sorted(printed) if k in kept},
        'printed_to_client_ms': {k: arrived[k] - printed[k] for k in sorted(printed) if k in arrived},
        'record_kinds': [r['kind'] for r in records],
        'shell_end': [r for r in records if r['kind'] == 'shell_end'],
        'sessions_before_after': [len(before.get('sessions', [])), len(call('GET', '/sessions')[1].get('sessions', []))],
    }, indent=1))

def perf():
    login(); wid = workspace()
    executor, server = pid('agent-hq-executor'), pid('agent-hq-server')
    log = '/work/ws/e07-ws/.fake-oc.log'
    def requests():
        try: return sum(1 for l in open(log) if l.startswith('output '))
        except OSError: return 0
    out, n = {}, 0
    for viewers in (0, 1, 8, 0, 1, 8):
        n += 1
        before = (usage(executor), usage(server), requests(), size('/work/state/spool/terminal'), size('/work/state/db'))
        started = time.time()
        sid = create(wid, 'SH:drip', 100 + n)
        a = attempt(sid)
        held = [Viewer(sid, a['attempt_id']) for _ in range(viewers)]
        ended = wait_end(sid)
        for v in held: v.done.wait(20)
        secs = time.time() - started
        after = (usage(executor), usage(server), requests(), size('/work/state/spool/terminal'), size('/work/state/db'))
        row = {'seconds': round(secs, 1), 'status': ended['status'],
               'executor_cpu_ms': after[0]['cpu_ms'] - before[0]['cpu_ms'], 'executor_rss_kb': after[0]['rss_kb'],
               'server_cpu_ms': after[1]['cpu_ms'] - before[1]['cpu_ms'], 'server_rss_kb': after[1]['rss_kb'],
               'output_requests': after[2] - before[2], 'terminal_bytes': after[3] - before[3],
               'database_bytes': after[4] - before[4]}
        if held:
            records, _ = read_all(sid, a['attempt_id'])
            lags = []
            for v in held:
                for at, f in v.frames:
                    lags += [at - r['at_ms'] for r in f.get('records', []) if r['kind'] == 'output']
            row['kept_to_client_ms_p50_p95'] = [percentile(lags, .5), percentile(lags, .95)]
            row['all_viewers_complete'] = all(v.records() == records for v in held)
            row['bytes_per_viewer'] = held[0].bytes
        out.setdefault('viewers_%d' % viewers, []).append(row)
    # A viewer that never reads, on a large output.
    sid = create(wid, 'SH:big', 200); a = attempt(sid)
    slow = Viewer(sid, a['attempt_id'], reading=False)
    started = time.time(); ended = wait_end(sid)
    out['slow_viewer_big_output'] = {'status': ended['status'], 'seconds': round(time.time() - started, 1),
                                     'server_rss_kb': usage(server)['rss_kb'], 'terminal_bytes_all': size('/work/state/spool/terminal')}
    slow.close()
    # Opening and closing again and again.
    sid = create(wid, 'SH:wait', 201); a = attempt(sid); time.sleep(2)
    time.sleep(12)  # the slow viewer is let go
    before = (usage(executor), usage(server), requests())
    refused = 0
    for _ in range(300):
        try: v = Viewer(sid, a['attempt_id']); time.sleep(0.01); v.close()
        except AssertionError: refused += 1; time.sleep(0.5)
    time.sleep(3)
    out['open_close_300'] = {'refused': refused, 'executor': [before[0], usage(executor)], 'server': [before[1], usage(server)],
                             'output_requests_meanwhile': requests() - before[2]}
    # Nothing runs a shell: the runtime is not asked.
    call('POST', '/sessions/%s/cancel' % sid, {}); wait_end(sid, 60)
    quiet = (usage(executor), usage(server), requests())
    time.sleep(60)
    out['idle_60s'] = {'output_requests': requests() - quiet[2],
                       'executor_cpu_ms': usage(executor)['cpu_ms'] - quiet[0]['cpu_ms'],
                       'server_cpu_ms': usage(server)['cpu_ms'] - quiet[1]['cpu_ms']}
    print(json.dumps(out, indent=1))

{'real': real, 'perf': perf}[sys.argv[1]]()
