#!/bin/bash
# usage: SP=<scratch folder> run.sh real|perf
# A disposable container (SurrealDB + Control Plane + Executor + runtime, stack of batch 2.1).
# <scratch>/bin holds the release binaries, surreal, OpenCode 2.5.1 as `opencode` and, for perf,
# the fake runtime of the backend tests as `fake-oc-server.py`.
set -u
D=$(dirname $(readlink -f $0)); SP=${SP:?}; MODE=${1:?real or perf}
IMG=rust:1.100.1-bookworm
C=ahq-e052-stack
runtime=/bin2/opencode; [ $MODE = perf ] && runtime=/bin2/fake-oc-server.py
docker run -d --rm --init --name $C --label agent-hq.task=AHQ-E05-B52 --user 1000:1000 --cpus 4 --memory 6g --memory-swap 6g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges -e RUNTIME_BIN=$runtime --tmpfs /work:uid=1000,gid=1000,mode=755,exec -v $SP/bin:/bin2:ro -v $D:/client:ro -v $D/../../e05-batch-02-1/tests/stack-real.sh:/stack.sh:ro $IMG bash /stack.sh > /dev/null || exit 1
for i in $(seq 90); do docker exec $C bash -c '(exec 3<>/dev/tcp/127.0.0.1/18080) 2>/dev/null && [ -s /work/state/cp.identity ] && [ -S /work/ipc/executor.sock ]' && break; sleep 1; done
sleep 3
docker exec $C timeout 900 python3 /client/client.py $MODE; code=$?
docker exec $C sh -c 'cat /work/state/server.log' > $SP/$MODE-server.log 2>&1
docker exec $C sh -c 'cat /work/state/executor.log' > $SP/$MODE-executor.log 2>&1
docker stop -t 3 $C > /dev/null
exit $code
