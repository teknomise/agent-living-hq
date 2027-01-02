#!/bin/bash
# usage: SP=<scratch folder> [DIST=<built UI>] run.sh real|fake <script.cjs>
# A disposable container (SurrealDB + Control Plane + Executor + runtime, stacks of batch 2.1) and the
# built UI. real = OpenCode 2.5.1 on its free route; fake = the deterministic runtime of the backend
# tests (no model). <scratch>/bin holds the release binaries, surreal, opencode and the fake runtime.
set -u
D=$(dirname $(readlink -f $0)); R=$(readlink -f $D/../../../..); SP=${SP:?}
MODE=${1:?real or fake}; SCRIPT=${2:?script}
IMG=rust@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
C=ahq-e053-stack
DIST=${DIST:-$R/dist}
stack=stack-real.sh; runtime=/bin2/opencode
[ $MODE = fake ] && { stack=stack-fixture.sh; runtime=/bin2/fake-oc-server.py; }
docker run -d --rm --init --name $C --label agent-hq.task=AHQ-E05-B53 --user 1000:1000 --cpus 4 --memory 6g --memory-swap 6g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges -e RUNTIME_BIN=$runtime -p 127.0.0.1:18319:18081 --tmpfs /work:uid=1000,gid=1000,mode=755,exec -v $SP/bin:/bin2:ro -v $D/../../e05-batch-02-1/tests/$stack:/stack.sh:ro $IMG bash /stack.sh > /dev/null || exit 1
(cd $R && AHQ_CP_URL=http://127.0.0.1:18319 exec node node_modules/vite/bin/vite.js preview --outDir $DIST --host 127.0.0.1 --port 3919 --strictPort > $SP/vite.log 2>&1) & V=$!
for i in $(seq 90); do curl -sf -o /dev/null http://127.0.0.1:3919/api/healthz && break; sleep 1; done
sleep 2
mkdir -p $SP/$MODE
(cd $SP && NODE_PATH=$SP/node_modules AHQ_C=$C SHOTS=$SP/$MODE MODE=$MODE timeout 1500 node $(readlink -f $D/$SCRIPT 2>/dev/null || echo $SCRIPT)); code=$?
docker exec $C sh -c "cat /work/state/server.log" > $SP/$MODE-server.log 2>&1
docker exec $C sh -c "cat /work/state/executor.log" > $SP/$MODE-executor.log 2>&1
kill $V; docker stop -t 3 $C > /dev/null
exit $code
