import sys
A='src/attention_api.rs'; S='src/attention.rs'
M={
 'D1-kunci-tanpa-rid':(A,'format!("perm:{attempt_id}:{rid}")','{ let _ = rid; format!("perm:{attempt_id}") }'),
 'D2-kunci-selalu-baru':(A,'format!("perm:{attempt_id}:{rid}")','format!("perm:{attempt_id}:{rid}:{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos())'),
 'S1-tanpa-tolak-basi':(A,') -> Option<ApiResult> {\n    // A decision',') -> Option<ApiResult> {\n    if true { return None; }\n    // A decision'),
 'S2-item-tutup-diterima':(A,'if !store::is_active(&i.state) {\n            return','if false {\n            return'),
 'S3-unverified-diterima':(A,'if i.state == store::UNVERIFIED =>','if false =>'),
 'A1-tanpa-cek-pemilik':(A,'if i.principal == principal => Ok(i)','if true || i.principal == principal => Ok(i)'),
 'A2-daftar-semua-pemilik':(S,'self.attention_where("principal=$v", principal)','self.attention_where("principal!=$v OR principal=$v", principal)'),
 'A3-tanpa-csrf':(A,'require_csrf(headers, via_cookie).map_err(auth_error)?;','let _ = via_cookie;'),
 'A4-tanpa-cek-dicabut':(A,'if is_revoked(state, &principal) {','if false && is_revoked(state, &principal) {'),
}
if sys.argv[1]=='list': print(' '.join(M)); sys.exit()
f,a,b=M[sys.argv[1]]
t=open(f).read()
assert t.count(a)==1,(sys.argv[1],t.count(a))
open(f,'w').write(t.replace(a,b))
