#!/bin/bash
# One protection removed per run; the named tests must then fail. usage: SP=.. mutate.sh <id> ...
SP=${SP:?}; export CPUS=4
run() { # id, file, old, new, target, filter
  local id=$1 f=$2 old=$3 new=$4 t=$5 filter=$6
  export MUTATE="python3 - '$f' <<'PY'
import sys
p=sys.argv[1]; t=open(p).read(); a='''$old'''; b='''$new'''
assert t.count(a)>=1, 'pattern'
open(p,'w').write(t.replace(a,b,1))
PY"
  NAME=mut-$id TARGET=$SP/mt/lane$LANE ARGS="-- $filter" $SP/suite.sh "$t" > $SP/mt/$id.log 2>&1
  echo "$id | $(/bin/grep -E '^TOTAL|BUILD FAILED|MUTATION_NOT' $SP/mt/$id.log | tail -1) | $(/bin/grep -oE '^test .* FAILED' $SP/mt/$id.log | sed 's/^test //;s/ \.\.\. FAILED//' | sort -u | tr '\n' ' ')"
}
C=src/command_ledger.rs; X=src/bin/agent-hq-executor.rs; A=src/commands_api.rs; S=src/sessions_api.rs; G=src/bin/agent-hq-server.rs
case $1 in
m1) run m1 $C "WHERE command_id=\$cid AND state='ACCEPTED' RETURN VALUE command_id" "WHERE command_id=\$cid RETURN VALUE command_id" "--test commands" "t02 t10_dup t12_dup";;
m2) run m2 $C 'ledger["ref"].as_str() == Some(command.ledger_ref.as_str())' 'true' "--lib" "absence";;
m3) run m3 $C 'number("entries").is_some_and(|n| n >= command.ledger_entries)' 'true' "--test commands" "t15_t16";;
m7) run m7 $S 'query["payload"]["void_if_absent"] = json!(true);' '' "--test commands" "t07_t16";;
m8) run m8 $X 'if record.state == RecordState::Voided {
        return Err' 'if false {
        return Err' "--test executor_identity" "e0406";;
m9) run m9 $X '_ if bound_elsewhere =>' '_ if false && bound_elsewhere =>' "--test executor_identity" "e0406";;
m10) run m10 $X 'if let Err(answer) = claim_command(shared, principal, parsed) {' 'if let (Err(answer), true) = (claim_command(shared, principal, parsed), parsed.idempotency_key.is_empty()) {' "--test executor_identity" "e0406";;
m11) run m11 $S '.is_some_and(|a| *a != last.attempt_id)' '.is_some_and(|_| false)' "--test commands" "t13";;
m17) run m17 $C "updated_ms=\$now \\
                     WHERE command_id=\$cid AND state='ACCEPTED' RETURN" "updated_ms=\$now \\
                     WHERE command_id=\$cid RETURN" "--test commands" "t06_t11";;
m18) run m18 $C 'open.clone().find(|c| c.payload_hash != n.digest)' 'open.clone().find(|_| false)' "--test commands" "t11";;
m19) run m19 $S 'if !earlier.command_state().is_final() {' 'if false {' "--test commands" "t08_t11";;
m16) run m16 $A '
        if !absence_is_proof(c, &answer["ledger"]) {
            put(
                &journal,' '
        if false {
            put(
                &journal,' "--test commands" "t06_t07";;
m12) run m12 $A 'if !absence_is_proof(c, &answer["ledger"])' 'if false' "--test commands" "t06_t07";;
m13) run m13 $G 'Ok(Some(c)) if c.is_session_command() =>' 'Ok(Some(c)) if false && c.is_session_command() =>' "--test commands" "t02_t03";;
m14) run m14 $A 'tokio::spawn(work).await.unwrap_or_else(|e| {' 'Ok::<_, String>(work.await).unwrap_or_else(|e| {' "--test commands" "t04";;
m15) run m15 $S 'if !unsent && !absence_is_proof(&command, &absent["ledger"])' 'if false' "--test commands" "t15_t16";;
esac
