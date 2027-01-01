# Who can really type into a session terminal: proven by files the shell creates.
import os, sys, json, time
exec(open('/work/ws.py').read())
st, s = call('POST', '/api/session' + LOC, {'location': {'directory': '/work/ws'}})
sid = s['data']['id']
def ticket(tid):
    return call('POST', f'/api/experimental/persistent-pty/{tid}/connect-token', {}, {'x-opencode-ticket': '1'})[1]['data']['ticket']
for proto in ('', '&input_protocol=1'):
    st, q = call('POST', f'/api/experimental/session/{sid}/terminal', {'command': '/bin/bash', 'args': ['--norc', '-i'], 'cwd': '/work/ws', 'title': 'roles', 'env': {}, 'size': {'cols': 80, 'rows': 24}})
    tid = q['data']['id']
    tag = 'framed' if proto else 'raw'
    print(f'=== input protocol: {tag}')
    def conn(att, extra):
        c = WS(f'/api/experimental/persistent-pty/{tid}/connect?ticket={ticket(tid)}&attachment_id={att}{extra}{proto}')
        _, ctl = c.read(1.5)
        return c, [x.decode(errors='replace') for x in ctl]
    def typed(c, name, as_frame=None):
        path = f'/work/ws/{tag}-{name}'
        line = f'touch {path}\n'
        if as_frame:
            c.send(json.dumps(as_frame(line)))
        else:
            c.send(line)
        time.sleep(1.5)
        return os.path.exists(path)
    one, ctl = conn('one', '&role=controller')
    print(' controller attached, says', ctl[0][:90] if ctl else None)
    ob, _ = conn('two', '&role=observer')
    if not proto:
        print(' controller types:', typed(one, 'controller'))
        print(' OBSERVER types:', typed(ob, 'observer'))
        taken, ctl = conn('four', '&role=controller&takeover=true')
        print(' after takeover by four:', [x[:90] for x in ctl if 'controller' in x][:1])
        print(' new controller types:', typed(taken, 'taken'))
        print(' OLD controller still types:', typed(one, 'old-after'), '| its socket closed:', one.closed)
        none, _ = conn('five', '')
        print(' no role given, no takeover -> closed:', none.closed)
    else:
        shapes = {'input': lambda d: {'type': 'input', 'data': d}, 'input+gen': lambda d: {'type': 'input', 'data': d, 'generation': 1}}
        for name, shape in shapes.items():
            one2, _ = conn('p-' + name, '&role=controller&takeover=true')
            print(f' frame {name}: controller types:', typed(one2, 'c-' + name, shape), 'closed', one2.closed)
        print(' plain text on framed observer:', typed(ob, 'observer-plain'), 'closed', ob.closed)
        o, ctl = ob.read(1)
        print(' observer heard', [x.decode(errors='replace')[:160] for x in ctl][:3])
    call('DELETE', f'/api/experimental/persistent-pty/{tid}')
