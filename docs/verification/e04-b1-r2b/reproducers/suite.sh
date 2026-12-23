#!/bin/bash
# Build once, then run every test target at the same time, each in its own container with
# --network none (own loopback: no port clashes between targets, no internet).
# usage: SP=.. NAME=.. [SRC] [TARGET] [MUTATE] [REPEAT=n] suite.sh "--test registry" "--test sessions" ...
SP=${SP:?}; NAME=${NAME:?}; T=${TARGET:-$SP/target}; W=$SP/work_$NAME
IMG=rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
NAME=$NAME $SP/run.sh "cargo test --locked --no-run $* 2>&1 | grep -E '^(error|warning: unused)|-->|Finished|could not' ; exit \${PIPESTATUS[0]}" || { echo "BUILD FAILED"; exit 1; }
mkdir -p $W/out; rm -f $W/out/*; chown 1000:1000 $W/out
i=0
for t in "$@"; do for r in $(seq ${REPEAT:-1}); do i=$((i+1)); n=$(echo "$t" | tr -d ' -')-$r
  docker run --init --rm --name $NAME-$i --label agent-hq.task=AHQ-E04-B1-R2B --network none --user 1000:1000 --cpus 4 --memory 6g --memory-swap 6g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges \
   -v $W/backend:/work:ro -v $T:/target -v $SP/cargohome:/cargohome -v $SP/surreal/surreal:/surreal:ro -w /work \
   -e CARGO_HOME=/cargohome -e HOME=/tmp -e CARGO_TARGET_DIR=/target -e CARGO_INCREMENTAL=0 -e AHQ_SURREAL_BIN=/surreal -e POC07_SURREAL_BIN=/surreal \
   $IMG cargo test --locked --offline $t ${ARGS:-} > $W/out/$n.log 2>&1 &
done; done; wait
for f in $W/out/*.log; do echo "== $(basename $f .log)"; grep -E "^test result|FAILED|panicked|^error" $f; done
echo "TOTAL passed=$(cat $W/out/*.log | sed -n 's/^test result.* \([0-9]*\) passed.*/\1/p' | paste -sd+ | bc) failed=$(cat $W/out/*.log | sed -n 's/^test result.* \([0-9]*\) failed.*/\1/p' | paste -sd+ | bc)"
