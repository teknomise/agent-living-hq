p='src/session_store.rs'; s=open(p).read()
old='''            if to.is_ended() {
                let ev = evidence.ok_or_else('''
assert s.count(old)==1
s=s.replace(old,'''            if to.is_ended() && evidence.is_some() {
                let ev = evidence.ok_or_else(''')
open(p,'w').write(s)
