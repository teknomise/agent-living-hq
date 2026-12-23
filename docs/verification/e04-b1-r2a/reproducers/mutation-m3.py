p='src/session_store.rs'; s=open(p).read()
old="IF array::len($open) > 0 {{ THROW 'UNRESOLVED_ATTEMPT'; }}; \\"
assert s.count(old)==1, s.count(old)
s=s.replace(old,"")
open(p,'w').write(s)
