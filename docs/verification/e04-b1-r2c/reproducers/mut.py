"""Targeted mutations for R2C. usage: mut.py <name> (in a copy of backend/); mut.py --list"""
import sys
M = {
    # F6 request identity
    'n01-workspace-not-compared': ('src/request_identity.rs', 'let canonical = serde_json::json!([\n            self.workspace_id,', 'let canonical = serde_json::json!([\n            "",'),
    'n02-scope-not-compared': ('src/request_identity.rs', '            task_text(self.scope),', '            Option::<&str>::None,'),
    'n03-prompt-case-folded': ('src/request_identity.rs', '            self.prompt,\n            task_text', '            self.prompt.to_lowercase(),\n            task_text'),
    'n04-any-payload-is-a-replay': ('src/session_store.rs', 'RequestMatch::Different => RegisterOutcome::RequestIdReused', 'RequestMatch::Different => RegisterOutcome::Replayed(Box::new(session))'),
    'n05-owner-ignored-in-lookup': ('src/session_store.rs', 'WHERE owner_principal=$owner AND client_request_id=$crid;', 'WHERE client_request_id=$crid;'),
    'n06-older-record-assumed-same': ('src/session_store.rs', 'RequestMatch::Unknown(why) => RegisterOutcome::NotComparable { sid, why }', 'RequestMatch::Unknown(_) => RegisterOutcome::Replayed(Box::new(session))'),
    'n07-digest-not-stored': ('src/session_store.rs', '.bind(("digest", digest.clone()))', '.bind(("digest", String::new()))'),
    # F5 classification, retry, deadline
    'n08-conflict-not-recognised': ('src/db.rs', 'Some(QueryError::TransactionConflict) => return DbFault::Conflict,', 'Some(QueryError::TransactionConflict) => return DbFault::Unavailable,'),
    'n09-stale-revision-not-recognised': ('src/db.rs', 'if e.is_thrown() && text.contains(REV_CONFLICT)', 'if false && text.contains(REV_CONFLICT)'),
    'n10-unavailable-treated-as-conflict': ('src/db.rs', '            fault: DbFault::Unavailable,\n            message: format!("no answer', '            fault: DbFault::Conflict,\n            message: format!("no answer'),
    'n11-contention-not-retried': ('src/db.rs', 'DbFault::Conflict | DbFault::StaleRevision => true,', 'DbFault::Conflict | DbFault::StaleRevision => false,'),
    'n12-no-deadline': ('src/db.rs', 'tokio::time::timeout(deadline, self.into_future())', 'tokio::time::timeout(deadline * 1000, self.into_future())'),
    'n13-first-error-hides-the-cause': ('src/db.rs', '            .or_else(|| errors.iter().find(|e| !consequence(e)))', '            .or_else(|| errors.iter().find(|e| consequence(e)))'),
    'n14-constraint-is-internal': ('src/db.rs', 'text.contains("already contains") || text.contains("must conform to")', 'text.contains("\\u{0}")'),
    # F7 migration safety and dispatch gate
    'n15-claim-for-ended-attempt': ('src/session_migrations.rs', 'WHERE phase NOT IN [{ENDED_PHASES}] {filter_and_order};"', 'WHERE phase != \'\' {filter_and_order};"'),
    'n16-foreign-claim-released': ('src/session_migrations.rs', 'Some(a) if a.sid != c.sid => {', 'Some(a) if a.sid != c.sid && !a.attempt_phase().is_ended() => {'),
    'n17-no-quarantine': ('src/session_migrations.rs', '        self.quarantine_unknown_values().await?;\n', ''),
    'n18-diagnostic-not-deduplicated': ('src/session_migrations.rs', '.bind(("diag_id", format!("{}:{about}", f.code)))', '.bind(("diag_id", format!("{}:{about}:{}", f.code, now())))'),
    'n19-bad-row-stops-the-start': ('src/session_migrations.rs', 'Err(e) if !matches!(e.fault, DbFault::Unavailable | DbFault::Timeout) => {', 'Err(e) if e.message.is_empty() => {'),
    'n20-orphans-not-reported': ('src/session_migrations.rs', '        if !sessions.contains(&a.sid) {\n            add(', '        if a.sid.is_empty() {\n            add('),
    'n21-repair-without-its-diagnostic': ('src/session_migrations.rs', '"BEGIN TRANSACTION; {sql} {DIAGNOSTIC} COMMIT TRANSACTION;"', '"BEGIN TRANSACTION; {sql} COMMIT TRANSACTION; IF true {{ sleep(15ms) }}; {DIAGNOSTIC}"'),
    'n22-dispatch-beside-open-attempt': ('src/session_store.rs', '                && alone)', '                && (alone || true))'),
    'n23-unknown-attempt-dispatched': ('src/session_store.rs', 'Ok(cur.attempt_phase() == AttemptPhase::Requested\n', 'Ok(!cur.attempt_phase().is_ended()\n'),
    'n24-claim-alone-does-not-block': ('src/session_store.rs', 'agg.attempts.last().filter(|_| agg.claim.is_none())', 'agg.attempts.last()'),
}
if sys.argv[1] == '--list':
    print(' '.join(M)); sys.exit()
f, a, b = M[sys.argv[1]]
s = open(f).read()
if s.count(a) != 1:
    sys.exit(f'{sys.argv[1]}: {s.count(a)} matches')
open(f, 'w').write(s.replace(a, b))
