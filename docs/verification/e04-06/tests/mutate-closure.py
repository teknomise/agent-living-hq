import sys
m,root=sys.argv[1:]
def sub(f,a,b):
    p=root+'/'+f; t=open(p).read(); assert t.count(a)>=1,(m,t.count(a)); open(p,'w').write(t.replace(a,b,1))
X='src/bin/agent-hq-executor.rs'; G='src/bin/agent-hq-server.rs'; C='src/command_ledger.rs'
M={'c1':(X,"    let working = in_progress();\n    (record(), working)","    let r = record();\n    (r, in_progress())"),
'c2':(C,'        && ledger["continues"] == true\n',''),
'c3':(G,'if resolve_owner(&state, &req.session_id).await != Some(caller) {','if false && resolve_owner(&state, &req.session_id).await != Some(caller) {'),
'c4':(G,'if !mutating && can_read(','if can_read('),
'c5':(G,'    tokio::time::timeout(limit, ipc_exchange(state, value))','    tokio::time::timeout(limit * 1000, ipc_exchange(state, value))'),
'c6':(G,'input_digest(&execution, payload["data"].as_str().unwrap_or(""))','command_digest(kind, &[&execution, &payload.to_string()])')}
M.update({
'n1':(X,"    let found = record(&mut held);\n","    let found = record(&mut held);\n    drop(held);\n"),
'n2':(C.replace('command_ledger','sessions_api'),"            unstored(&m)\n","            registry_failure(&m)\n"),
'n4':('src/ledger.rs',"known_length.is_some_and(|known| entries < known)","known_length.is_some_and(|known| entries < known && false)"),
'n6':('src/ledger.rs',"if is_last && !ends_with_newline {\n                            // Only","if false && is_last && !ends_with_newline {\n                            // Only"),
'n7':(G,'if req.fixture_mode == "opencode"\n        ||','if via_cookie && req.fixture_mode == "opencode"\n        ||'),
'n9':(G,"let sent = if unsent {","let sent = if unsent || true {"),
})
sub(*M[m])
