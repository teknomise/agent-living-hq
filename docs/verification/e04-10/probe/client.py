import base64, json, sys, threading, time, urllib.request
PW = sys.argv[1]
H = {'authorization': 'Basic ' + base64.b64encode(f'opencode:{PW}'.encode()).decode(), 'content-type': 'application/json'}
B = 'http://127.0.0.1:4096'
def call(m, p, body=None):
    r = urllib.request.Request(B + p, method=m, headers=H, data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(r, timeout=20) as x: return x.status, x.read().decode()
    except urllib.error.HTTPError as e: return e.code, e.read().decode()
events = []
def listen():
    with urllib.request.urlopen(urllib.request.Request(B + '/api/event', headers=H), timeout=300) as x:
        for line in x:
            if line.startswith(b'data:'): events.append((time.time(), json.loads(line[5:])))
threading.Thread(target=listen, daemon=True).start(); time.sleep(1)
print('PROVIDERS', call('GET', '/api/provider')[1][:300])
print('USAGE', call('GET', '/api/experimental/usage/limits'))
models = ['ok', 'r429ra', 'r429short', 'r429', 'quota', 'free', 'pay', 'auth', 'down']
sids = {}
for m in models:
    s, t = call('POST', '/api/session', {'model': {'providerID': 'fake', 'id': m}})
    sid = json.loads(t)['data']['id']; sids[sid] = m
    s2, t2 = call('POST', f'/api/session/{sid}/prompt', {'text': 'say DONE'})
    if s2 >= 300: print(m, 'PROMPT', s2, t2[:200])
start = time.time(); time.sleep(150)
for sid, m in sids.items():
    seen = []
    for t, e in events:
        d = e.get('data') or {}
        if d.get('sessionID') != sid: continue
        ty = e['type']
        if ty.startswith(('session.execution', 'session.retry', 'session.step.failed', 'session.usage', 'session.step.ended')):
            keep = {k: d[k] for k in ('error', 'attempt', 'cost', 'tokens') if k in d}
            if 'at' in d: keep['in_s'] = round(d['at'] / 1000 - t, 1)
            seen.append(f'+{t-start:.0f}s {ty} {json.dumps(keep)[:260]}')
    print('==', m); print('\n'.join((seen[:3] + seen[-3:] if len(seen) > 6 else seen)))
