import sys
m,root=sys.argv[1:]
X='src/bin/agent-hq-executor.rs'; A='src/sessions_api.rs'; R='src/resources.rs'; T='src/session_store.rs'; C='src/cgroup.rs'; L='src/liveness.rs'
M={
'guard':(T,"IF array::len($room) != 1 { THROW 'REGISTRY_REV_CONFLICT'; };","",'--test resources'),
'freed':(A,"open.iter().filter(|a| !slot_free(&a.attempt_id)) {","open.iter() {",'--test resources'),
'unknown':(R,'None => add("CAPACITY_UNKNOWN", NAMES[i], Some(need), None),','None => {}','--lib'),
'policy':(X,'given.is_some_and(|r| r != self.policy.revision)','given.is_some_and(|r| r.is_empty())','--test executor_identity'),
'required':(R,'if p.enforcement_required && !r.enforceable {','if p.enforcement_required && r.enforceable {','--test resources'),
'disk':(R,'(Some(free), Some(min)) if free >= *min => {}','(Some(_), Some(_)) => {}','--test resources'),
'mixed':(A,'map.get(executor_sid).cloned()','map.values().next().cloned()','--test resources'),
'enter':(C,'''    if let Err(e) = entered {
        eprintln!("[agent-hq-executor] cgroup not entered: {e}");
        std::process::exit(NOT_ENTERED);
    }''','    let _ = entered;','--test resources'),
'oom':(L,'if killed && f.exit','if f.exit','--lib'),
'held':(R,'let left = budget.saturating_sub(held_by[i]);','let left = budget;','--test resources'),
'stale':(A,'if link == Link::Responsive || age == "unknown" { age } else { "stale" }','age','--test resources'),
'reserve':(A,'if reserved.policy_revision.is_empty() {','if false {','--test resources'),
}
if m=='list': print(*M); sys.exit()
f,a,b,t=M[m]
if root=='t': print(t); sys.exit()
p=root+'/'+f; s=open(p).read(); assert s.count(a)==1,(m,s.count(a)); open(p,'w').write(s.replace(a,b,1))
