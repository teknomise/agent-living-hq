import os, sys
A='src/continuity_api.rs'; Q='src/commands_api.rs'; P='src/sessions_api.rs'; S='src/session_state.rs'; R='src/recovery.rs'; C='src/checkpoint.rs'
M={
 'C1-checkpoint-rusak-dipakai':(C,'self.digest == self.content_digest()','true'),
 'C2-duplikat-tidak-ditahan':(C,'filter(|c| c.material_digest == item.material_digest)','filter(|_| false)'),
 'C3-luar-dianggap-agen':(A,'(false, false) => "external",','(false, false) => "agent",'),
 'R1-boot-sama-diterima':(S,'if now == a.host_boot_id {','if false {'),
 'R2-tindakan-basi-diterima':(A,'if last.attempt_id != req.attempt_id || last.phase != req.phase {','if false {'),
 'R3-tindakan-tak-tersedia-diterima':(A,'if !recovery::actions(&seen.facts()).contains(&req.action.as_str()) {','if false {'),
 'R4-ditawarkan-saat-ditahan':(R,'if phase.is_ended() && !f.blocked {','if true {'),
 'R5-tanpa-cek-pemilik':(A,'    sessions_api::load_owned_session(state, &principal, sid).await?;\n',''),
 'F1-eksekusi-ulang-tidak-dicari':(A,'if let Some(s) = made.into_iter().find(|s| s.client_request_id == request_id) {','if let Some(s) = made.into_iter().find(|_| false) {'),
 'F3-sisa-proses-mengubah-attempt':(Q,'let leftovers = c.command_type == "session.stop" && c.target == "leftovers";','let leftovers = false;'),
 'F4-akhir-tak-terbukti-menghalangi':(P,'let proven = resp["recorded_end"] == true\n        && TerminalEvidence::report_is_verified_clean(&resp["report"]).is_ok();','let proven = resp["recorded_end"] == true;'),
 'F5-tinjauan-tanpa-ikatan':(A,'if expected.is_some_and(|d| snapshot.as_ref().is_none_or(|s| s.digest != d)) {','if false {'),
 'F6-potret-rusak-dipakai':(C,'Ok(rows.into_iter().find(Snapshot::is_intact))','Ok(rows.into_iter().next())'),
 'F7-tanpa-bukti-dianggap-luar':(A,'(false, false) if unrecorded => "unknown",','(false, false) if false => "unknown",'),
 'F8-berkas-besar-dianggap-sama':(A,'let status = if *truncated || before.truncated || unread {','let status = if *truncated || before.truncated {'),
}
if sys.argv[1]=='list': print(' '.join(os.environ.get('ONLY','').split() or M)); sys.exit()
f,a,b=M[sys.argv[1]]
t=open(f).read()
assert t.count(a)==1,(sys.argv[1],t.count(a))
open(f,'w').write(t.replace(a,b))
