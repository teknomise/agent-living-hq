import sys, json
exec(open('/work/ws.py').read())
mode = sys.argv[2]
if mode == 'before':
    sid = call('POST', '/api/session' + LOC, {'location': {'directory': '/work/ws'}})[1]['data']['id']
    t = call('POST', f'/api/experimental/session/{sid}/terminal', {'command': '/bin/bash', 'args': ['--norc', '-c', 'echo BEFORE-RESTART; sleep 600'], 'cwd': '/work/ws', 'title': 'r', 'env': {}, 'size': {'cols': 80, 'rows': 24}})[1]['data']
    p = call('POST', '/api/pty' + LOC, {'command': '/bin/bash', 'args': ['--norc', '-c', 'sleep 600'], 'cwd': '/work/ws'})[1]['data']
    json.dump({'sid': sid, 'tid': t['id'], 'tpid': t['pid'], 'pid': p['id'], 'ppid': p['pid']}, open('/work/restart.json', 'w'))
    print('made', t['id'], p['id'])
else:
    k = json.load(open('/work/restart.json'))
    st, l = call('GET', f"/api/experimental/session/{k['sid']}/terminal")
    print('session terminals after restart', st, [(x['id'] == k['tid'], x['status']) for x in l['data']] if st == 200 else l)
    st, sn = call('GET', f"/api/experimental/persistent-pty/{k['tid']}/snapshot")
    print('snapshot', st, 'history kept', st == 200 and 'BEFORE-RESTART' in sn['data']['text'])
    st, l = call('GET', '/api/pty' + LOC)
    print('general pty after restart', st, len(l['data']))
    print('session itself', call('GET', f"/api/session/{k['sid']}")[0])
    call('DELETE', f"/api/experimental/persistent-pty/{k['tid']}")
