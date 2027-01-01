import json
d = json.load(open('/work/doc.json'))
for p, ops in d['paths'].items():
    if ('pty' in p or p.endswith('/terminal')) and ('connect' in p or 'persistent' in p or p.endswith('/terminal')):
        for m, o in ops.items():
            for x in o.get('parameters', []):
                print(m.upper(), p, x['name'], x.get('required'), json.dumps(x.get('schema'))[:200], (x.get('description') or '')[:200])
            if o.get('description'):
                print('   DESC', o['description'][:700])
