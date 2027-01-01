import os, sys, json, time, struct
exec(open('/work/ws.py').read())
sid = call('POST', '/api/session' + LOC, {'location': {'directory': '/work/ws'}})[1]['data']['id']
q = call('POST', f'/api/experimental/session/{sid}/terminal', {'command': '/bin/bash', 'args': ['--norc', '-i'], 'cwd': '/work/ws', 'title': 'framed', 'env': {}, 'size': {'cols': 80, 'rows': 24}})[1]['data']
tid = q['id']
def conn(att, extra):
    t = call('POST', f'/api/experimental/persistent-pty/{tid}/connect-token', {}, {'x-opencode-ticket': '1'})[1]['data']['ticket']
    c = WS(f'/api/experimental/persistent-pty/{tid}/connect?ticket={t}&attachment_id={att}&input_protocol=1{extra}')
    first = [x.decode(errors='replace') for x in c.read(1.5)[1]]
    return c, first
def frame(kind, cols, rows, data=b''):
    return bytes([kind]) + struct.pack('>HH', cols, rows) + data
def typed(c, name, cols=80, rows=24):
    c.send(frame(1, cols, rows, f'touch /work/ws/f-{name}\n'.encode()), 2)
    time.sleep(1.5)
    told = [x.decode(errors='replace') for x in c.read(0.5)[1]]
    return os.path.exists(f'/work/ws/f-{name}'), [x[:80] for x in told if 'controller' in x or 'resized' in x][:2]
def size():
    return call('GET', f'/api/experimental/persistent-pty/{tid}')[1]['data']['size']
one, f1 = conn('one', '&role=controller')
print('roles told:', json.loads(f1[0]).get('role'), end=' ')
ob, f2 = conn('two', '&role=observer')
print(json.loads(f2[0]).get('role'))
print('controller types', typed(one, 'controller'))
print('OBSERVER types (other size 60x20)', typed(ob, 'observer', 60, 20), 'size now', size())
four, f4 = conn('four', '&role=controller&takeover=true')
print('after takeover, new types', typed(four, 'taken'))
print('OLD controller types', typed(one, 'old-after', 70, 22), 'size now', size())
print('new controller types again', typed(four, 'taken-again'))
