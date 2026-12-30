import sys
m,root=sys.argv[1:]
A='src/sessions_api.rs'; Q='src/queue_store.rs'; S='src/queue_api.rs'; W='src/workspace.rs'; C='src/command_ledger.rs'; T='src/session_store.rs'
M={
'nested':(W,'within(self, other) || within(other, self)','self.path == other.path','--test queue t08'),
'inode':(W,'|| b.chain.first().is_some_and(|top| a.chain.contains(top))','','--lib workspace'),
'room':(T,"IF array::len($room) != 1 { THROW 'REGISTRY_REV_CONFLICT'; };","",'--test registry e040'),
'release_early':(Q,'WHERE $ended = true AND attempt_id=$aid','WHERE attempt_id=$aid','--test queue t1'),
'release_other':(Q,"WHERE $ended = true AND attempt_id=$aid AND state='HELD'","WHERE $ended = true AND state='HELD'",'--test queue t06'),
'send_queued':(C,"AND 'QUEUED' NOT IN (SELECT VALUE phase \\\n                       FROM execution_attempt WHERE attempt_id = $parent.attempt_id) \\","\\",'--test queue t18_let'),
'requeue_sent':(Q,'c.command_state() == CommandState::Accepted && c.send_count == 0','true','--test commands'),
'requeue_sent2':(Q,"SET updated_ms=$now \\\n                       WHERE command_id=$cmd AND state='ACCEPTED' RETURN","SET updated_ms=$now, state='ACCEPTED' \\\n                       WHERE command_id=$cmd RETURN",'--test commands'),
'fifo':(S,'if ahead.iter().any(|p| p.overlaps(&place))','if false','--test queue t'),
'writer':(S,'writers.iter().filter(|w| w.place().overlaps(place))','writers.iter().filter(|w| false && w.place().overlaps(place))','--test queue t'),
'unproven':(S,'if unproven(&w.attempt_id) {','if false {','--test queue t1'),
'order':(Q,'priority DESC, seq ASC','priority DESC, seq DESC','--test queue t0'),
'priority':(Q,'priority DESC, seq ASC','seq ASC','--test queue the_order'),
'revoked':(S,'if is_revoked(state, &e.principal)','if false','--test queue the_order'),
'paused':(S,'if state.queue_paused {','if false {','--test queue a_paused'),
'cancel_late':(Q,"if cur.attempt_phase() != AttemptPhase::Queued {\n                return Ok(false);","if false {\n                return Ok(false);",'--test queue t17_cancel_and'),
'admit_gone':(Q,"IF array::len($went) != 1 OR array::len($left) != 1 {{ THROW 'REGISTRY_REV_CONFLICT'; }}; \\\n                     DELETE workspace_writer","DELETE workspace_writer",'--test queue t17'),
'cancel_keeps_cmd':(Q,"SET state='REJECTED', updated_ms=$now, \\\n                       reason='CANCELLED_IN_QUEUE'","SET updated_ms=$now, \\\n                       reason='CANCELLED_IN_QUEUE'",'--test queue t04'),
'link_name':(S,'Place::of(&root.join(&dir))','Ok::<_, ()>(Place{path: w.canonical_path.clone(), chain: vec![]})','--test queue a_dir'),
'put_back':(S,'if unsent && journal','if false && unsent && journal','--test queue t18_let'),
}
BOTH={'requeue_both':(['requeue_sent','requeue_sent2'],'--test registry e040'),'admit_both':(['admit_gone','admit_look'],'--test queue t17')}
M['admit_look']=(Q,"if cur.attempt_phase() != AttemptPhase::Queued {\n                return Ok(Admitted::Gone);","if false {\n                return Ok(Admitted::Gone);",'--test queue t17')
if m=='list' and root=='again': print('room release_other requeue_both admit_both admit_look'); sys.exit()
if m in BOTH:
    if root=='t': print(BOTH[m][1])
    else:
        import subprocess
        for x in BOTH[m][0]: subprocess.check_call([sys.executable,sys.argv[0],x,root])
    sys.exit()
if m=='list': print(*M); sys.exit()
f,a,b,t=M[m]
if root=='t': print(t); sys.exit()
p=root+'/'+f; s=open(p).read(); assert s.count(a)==1,(m,s.count(a)); open(p,'w').write(s.replace(a,b,1))
