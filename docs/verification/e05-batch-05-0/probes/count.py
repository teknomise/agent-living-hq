import sys, json
exec(open('/work/ws.py').read())
m = json.dumps(call('GET', f'/api/session/{sys.argv[2]}/message')[1], ensure_ascii=False)
print(json.dumps({'sessions': len(call('GET', '/api/session' + LOC)[1]['data']), 'typed': m.count('DARI-BROWSER'), 'permissions': len(call('GET', f'/api/session/{sys.argv[2]}/permission')[1]['data'])}))
