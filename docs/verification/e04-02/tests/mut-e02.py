import sys
m,root=sys.argv[1:]
X='src/bin/agent-hq-executor.rs'; A='src/sessions_api.rs'; L='src/liveness.rs'
M={
'g1':(X,'    if !open.is_empty() {\n        return mine("this_executor");','    if false {\n        return mine("this_executor");'),
'g2':(X,'t.starts_with(&shared.ledger_scope) && ',''),
'g3':(X,'Some(_) => mine("earlier_executor")','Some(_) => None'),
'g4':(X,'if clear_looks >= 2','if clear_looks >= 2000000'),
'g5':(A,'            Ok(Some(earlier)) => earlier_answer(&state, earlier).await,\n            Err(m) => journal_failure(m),\n        };\n    }\n    let sid','            Ok(Some(_)) => e,\n            Err(m) => journal_failure(m),\n        };\n    }\n    let sid'),
's1':(X,'p.starttime == start && p.is_active()','p.is_active()'),
's2':(X,'    if report.status != TerminalStatus::VerifiedCleanWithinSession {\n        return None;\n    }\n    Some(json!({','    Some(json!({'),
's3':(X,'            if !clean {','            if !entry.terminal_recorded {'),
's4':(X,'"recorded_end": ended.is_some()','"recorded_end": false'),
'h1':(X,'parsed.payload["may_be_busy"] != true','parsed.payload["may_be_busy"] != 7'),
'h2':(L,'if self.answered_at.is_some_and(|t| t > asked)','if false && self.answered_at.is_some_and(|t| t > asked)'),
'h3':(L,'    } else if replaced {\n        Some("RUNTIME_NOT_OWNED")\n    } else {\n        executor_gone\n    };\n    let message','    } else {\n        executor_gone\n    };\n    let message'),
}
if m=='list': print(*M); sys.exit()
f,a,b=M[m]; p=root+'/'+f; t=open(p).read(); assert t.count(a)>=1,(m,t.count(a)); open(p,'w').write(t.replace(a,b,1))
