import sys
m,root=sys.argv[1:]
def sub(f,a,b):
    p=root+'/'+f; t=open(p).read(); assert t.count(a)==1,(m,t.count(a)); open(p,'w').write(t.replace(a,b))
C='src/command_ledger.rs'; S='src/sessions_api.rs'
if m=='m17': sub(C,"""reason='NOT_SENT', updated_ms=$now \\
                     WHERE command_id=$cid AND state='ACCEPTED'""","""reason='NOT_SENT', updated_ms=$now \\
                     WHERE command_id=$cid""")
if m=='m18': sub(C,'open.clone().find(|c| c.payload_hash != n.digest)','open.clone().find(|_| false)')
if m=='m19':
    sub(S,'if !earlier.command_state().is_final() {','if false {')
    t=open(root+'/'+S).read(); n=t.count('super::commands_api::spawn_resolver('); assert n>=3
    open(root+'/'+S,'w').write(t.replace('super::commands_api::spawn_resolver(','let _ = ('))
