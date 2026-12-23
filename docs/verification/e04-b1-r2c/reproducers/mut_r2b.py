import sys
M={
'm01-instance-id-constant':('src/bin/agent-hq-executor.rs','    Ok(format!("exi-{hex}"))','    let _ = hex; Ok(format!("exi-{}", "0".repeat(32)))'),
'm02-any-instance-may-report':('src/session_store.rs','if bound.is_empty() || (','if true || bound.is_empty() || ('),
'm03-session-write-not-attempt-bound':('src/session_store.rs','agg.current().filter(|c| c.attempt_id == attempt_id)','agg.current()'),
'm04-running-may-regress':('src/session_state.rs','Self::Running | Self::ReconciledRunning => to != Self::Executing,','Self::Running | Self::ReconciledRunning => true,'),
'm05-session-state-not-a-projection':('src/session_store.rs','ExecutionState::for_phase(phase) != to && !fresh','ExecutionState::for_phase(phase) != to && !fresh && false'),
'm06-no-revision-guard-in-transaction':('src/session_store.rs','WHERE sid=$sid AND (registry_rev ?? 0) = $rev RETURN sid','WHERE sid=$sid RETURN sid'),
'm07-stale-basis-accepted':('src/session_store.rs','r.basis_rev.filter(|b| *b != agg.session.registry_rev)','r.basis_rev.filter(|_| false)'),
'm08-attempt-number-unchecked':('src/session_store.rs','if a.attempt_no != expected {','if false {'),
'm09-terminal-update-in-two-transactions':('src/session_store.rs','''{SESSION_GUARD} \\
                     UPDATE execution_attempt SET phase=$phase''','''{SESSION_GUARD} COMMIT TRANSACTION; BEGIN TRANSACTION; \\
                     UPDATE execution_attempt SET phase=$phase'''),
'm10-open-in-two-transactions':('src/session_store.rs','''{SESSION_GUARD} \\
                     LET $open''','''{SESSION_GUARD} COMMIT TRANSACTION; BEGIN TRANSACTION; \\
                     LET $open'''),
'm11-claim-released-on-any-phase':('src/session_store.rs','WHERE $ended = true AND attempt_id=$aid','WHERE attempt_id=$aid'),
'm12-no-watcher-after-unstored-ack':('src/sessions_api.rs','''        // The process exists whether or not that write succeeded.
        watch();''','''        if bound.is_ok() { watch(); }'''),
'm13-watcher-gives-up':('src/sessions_api.rs','None if errors > 150 => 10_000,','None if errors > 150 => return None,'),
'm14-replay-reattributed-to-new-instance':('src/bin/agent-hq-executor.rs','"spawn_instance_id": record.executor_instance_id,','"spawn_instance_id": shared.instance_id,'),
'm15-non-current-attempt-drives-session':('src/session_store.rs','if self.current()?.attempt_id != attempt_id {','if false {'),
'm16-evidence-of-another-instance':('src/session_state.rs','a.executor_instance_id.is_empty() || self.','true || self.'),
'm17-late-ack-rebinds':('src/session_store.rs','if !cur.executor_session_id.is_empty() {\n                if cur','if false {\n                if cur'),
}
f,a,b=M[sys.argv[1]]; s=open(f).read(); assert a in s,sys.argv[1]; open(f,'w').write(s.replace(a,b))
