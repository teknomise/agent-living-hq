# Option D: what the runtime tells about a running shell tool, while it runs.
import sys, json, time, threading, urllib.request
exec(open('/work/ws.py').read())
for _ in range(30):
    try:
        if call('GET', '/api/info')[0] == 200: break
    except OSError:
        time.sleep(1)
RULES = [{'action': 'shell', 'resource': '*', 'effect': 'allow'}]
sid = call('POST', '/api/session', {'location': {'directory': '/work/ws'}, 'title': 'tool-probe', 'permissions': RULES})[1]['data']['id']
events, T0 = [], time.time()
def listen():
    req = urllib.request.Request(f'http://127.0.0.1:{PORT}/api/event', headers={'authorization': AUTH, 'accept': 'text/event-stream'})
    for line in urllib.request.urlopen(req, timeout=120):
        if line.startswith(b'data:'):
            events.append((round(time.time() - T0, 1), line[5:].decode()))
threading.Thread(target=listen, daemon=True).start()
time.sleep(1)
CMD = "for i in 1 2 3 4 5 6; do echo STEP-$i; sleep 2; done"
call('POST', f'/api/session/{sid}/prompt', {'text': 'Run exactly this shell command and nothing else, then reply OK: ' + CMD})
seen, listed = [], []
for _ in range(60):
    time.sleep(1)
    st, l = call('GET', '/api/shell' + LOC)
    running = [x for x in l['data'] if 'STEP' in x['command']] if st == 200 else []
    if running:
        o = call('GET', f"/api/shell/{running[0]['id']}/output{LOC}")[1]['data']
        listed.append((round(time.time() - T0, 1), o['output'].count('STEP-'), o['cursor'], running[0]['metadata']))
    if any('session.tool.success' in e or 'session.tool.ended' in e for _, e in events):
        break
print('GET /api/shell while running:', [(a, b, c) for a, b, c, _ in listed][:8], '| metadata keys', sorted(listed[0][3]) if listed else None)
kinds = {}
for at, e in events:
    j = json.loads(e)
    if j.get('data', {}).get('sessionID') in (sid, None) and (j.get('type', '').startswith(('session.tool', 'shell', 'session.shell'))):
        k = j['type']
        kinds.setdefault(k, []).append((at, e.count('STEP-')))
print('events:', {k: v[:8] for k, v in kinds.items()})
