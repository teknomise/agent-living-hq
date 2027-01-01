import sys, json, time
exec(open('/work/ws.py').read())
RULES = [{'action': 'edit', 'resource': '*', 'effect': 'ask'}, {'action': 'shell', 'resource': '*', 'effect': 'ask'}]
sid = call('POST', '/api/session', {'location': {'directory': '/work/ws'}, 'title': 'poc', 'permissions': RULES})[1]['data']['id']
call('POST', f'/api/session/{sid}/prompt', {'text': 'Do not use any tool. Reply with exactly: Halo dari sesi yang sudah ada ✅ ünïcødé 漢字'})
for _ in range(90):
    m = json.dumps(call('GET', f'/api/session/{sid}/message')[1], ensure_ascii=False)
    if m.count('Halo dari sesi') >= 2: break
    time.sleep(1)
print(sid)
