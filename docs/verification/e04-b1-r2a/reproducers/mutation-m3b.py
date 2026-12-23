p='src/sessions_api.rs'; s=open(p).read()
old='''fn is_terminal(attempt: &AttemptOut) -> bool {
    attempt.attempt_phase().is_ended()
}'''
assert s.count(old)==1
s=s.replace(old,'''fn is_terminal(attempt: &AttemptOut) -> bool {
    attempt.ended_ms > 0 || attempt.attempt_phase() == AttemptPhase::CancelUnverified
}''')
open(p,'w').write(s)
