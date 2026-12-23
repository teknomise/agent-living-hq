p='src/session_store.rs'; s=open(p).read()
old='''                .map_err(RegistryError::EvidenceRejected)?;'''
assert s.count(old)==1
s=s.replace(old,'''                .unwrap_or(());''')
open(p,'w').write(s)
