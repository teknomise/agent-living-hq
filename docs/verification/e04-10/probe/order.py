import base64, json, sys, threading, time, urllib.request
H = {'authorization': 'Basic ' + base64.b64encode(f'opencode:{sys.argv[1]}'.encode()).decode(), 'content-type': 'application/json'}
B = 'http://127.0.0.1:4096'
def call(m, p, body=None):
    r = urllib.request.Request(B + p, method=m, headers=H, data=None if body is None else json.dumps(body).encode())
    with urllib.request.urlopen(r, timeout=20) as x: return x.status, x.read().decode()
raw = []
def listen():
    with urllib.request.urlopen(urllib.request.Request(B + '/api/event', headers=H), timeout=300) as x:
        for line in x:
            if line.strip(): raw.append((time.time(), line.decode().strip()[:90]))
threading.Thread(target=listen, daemon=True).start(); time.sleep(1)
sid = json.loads(call('POST', '/api/session', {'model': {'providerID': 'fake', 'id': 'ok'}})[1])['data']['id']
for n in (1, 2):
    call('POST', f'/api/session/{sid}/prompt', {'text': f'say DONE {n}'}); time.sleep(6)
for m in json.loads(call('GET', f'/api/session/{sid}/message')[1])['data']:
    print('MSG', m.get('type'), json.dumps(m.get('time')), json.dumps(m.get('model'))[:80], str(m.get('text', ''))[:20])
start = time.time(); time.sleep(60)
for t, l in raw:
    if t >= start: print(f'IDLE +{t-start:.0f}s {l}')
