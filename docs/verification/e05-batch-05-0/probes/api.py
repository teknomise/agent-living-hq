import json, sys
d = json.load(open('/work/doc.json'))
print(d['info'])
def res(s, depth=0):
    if not isinstance(s, dict): return s
    if '$ref' in s:
        return res(d['components']['schemas'][s['$ref'].split('/')[-1]], depth)
    if 'properties' in s:
        return {k: (res(v, depth + 1) if depth < 1 else v.get('type', v.get('$ref', '?').split('/')[-1])) for k, v in s['properties'].items()}
    return s.get('type') or s.get('$ref') or list(s)[:3]
for p, ops in d['paths'].items():
    for m, o in ops.items():
        if any(w in p for w in sys.argv[1:]):
            body = o.get('requestBody', {}).get('content', {}).get('application/json', {}).get('schema')
            print(m.upper(), p, '|', o.get('operationId'), '|', (o.get('summary') or ''), '|', (o.get('description') or '')[:200])
            print('    params', [x['name'] for x in o.get('parameters', [])], 'body', json.dumps(res(body))[:400] if body else None)
            r = o.get('responses', {}).get('200', {}).get('content', {})
            print('    resp', list(r), json.dumps(res(next(iter(r.values())).get('schema')))[:300] if r else list(o.get('responses', {}))[:4])
print('ALL', len(d['paths']), ' '.join(sorted(d['paths'])))
