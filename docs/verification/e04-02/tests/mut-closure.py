import sys
m,root=sys.argv[1:]
X='src/bin/agent-hq-executor.rs'; A='src/sessions_api.rs'
M={
'g5':(A,'    earlier.await.unwrap_or(refusal)','    let _ = earlier.await;\n    refusal'),
's2':(X,'ended_by != "cancel" && status == TerminalStatus::VerifiedCleanWithinSession','ended_by != "cancel"'),
'rA':(X,'if !ended || !holds_slot {','if !holds_slot {'),
'rB':(X,'    if !open() {\n        return None;\n    }\n    let held','    let held'),
'rC':(X,'self.clear_looks >= 2','self.clear_looks >= 1'),
'rD':(X,'by_token.chain(by_record).collect()','{\n        let _ = by_record;\n        by_token.collect()\n    }'),
'lost':(A,'    (held >= slots).then(||','    (held > slots).then(||'),
}
if m=='list': print(*M); sys.exit()
f,a,b=M[m]; p=root+'/'+f; t=open(p).read(); assert t.count(a)==1,(m,t.count(a)); open(p,'w').write(t.replace(a,b,1))
