import sys
f=sys.argv[1]; t=open(f).read()
def rep(a,b):
    global t
    assert t.count(a)==1,(t.count(a),a); t=t.replace(a,b)
rep("def save(d): json.dump(d, open(STATE, 'w'))\n","""# Several servers may share one workspace: one writer at a time, and readers never see half a file.
def change(fn):
    with open(STATE + '.lock', 'w') as l:
        fcntl.flock(l, fcntl.LOCK_EX)
        d = load(); fn(d); tmp = STATE + '.' + str(os.getpid())
        with open(tmp, 'w') as f: json.dump(d, f)
        os.replace(tmp, STATE)
""")
i=t.index("# Fake official `opencode serve")
j=t.index("import base64, json, os,", i)
t=t[:j]+"import base64, fcntl, json, os,"+t[j+len("import base64, json, os,"):]
rep("""    d = load()
    d[sid]['time'] = {'created': d[sid]['time']['created'], 'busy': int(time.time() * 1000)}
    save(d)
""","""    change(lambda d: d[sid].update(time={'created': d[sid]['time']['created'], 'busy': int(time.time() * 1000)}))
""")
rep("""    d = load(); d[sid]['time']['idle'] = int(time.time() * 1000); d[sid]['outcome'] = 'succeeded'; save(d)
""","""    change(lambda d: (d[sid]['time'].update(idle=int(time.time() * 1000)), d[sid].update(outcome='succeeded')))
""")
rep("""            sid = 'ses_fake' + secrets.token_hex(5); d = load()
            d[sid] = {'time': {'created': int(time.time() * 1000)}, 'location': b.get('location')}; save(d)
""","""            sid = 'ses_fake' + secrets.token_hex(5)
            change(lambda d: d.update({sid: {'time': {'created': int(time.time() * 1000)}, 'location': b.get('location')}}))
""")
open(f,'w').write(t)
