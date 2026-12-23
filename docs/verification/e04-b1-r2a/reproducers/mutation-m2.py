p='src/session_store.rs'; s=open(p).read()
old='.bind(("ended", to.is_ended()))'
assert s.count(old)==1
s=s.replace(old,'.bind(("ended", to.is_ended() || to == AttemptPhase::CancelUnverified))')
open(p,'w').write(s)
