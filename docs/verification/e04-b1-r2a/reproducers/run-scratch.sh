#!/bin/bash
# usage: SP=<scratchpad> [SRC=<backend dir>] [NAME=x] [EXTRA_TESTS=dir] [MUTATE=cmd] run2.sh "<cmd in /work>"
SP=${SP:?}
SRC=${SRC:-/usr/local/share/ai-projects/agent-living-hq/backend}
NAME=${NAME:-agent-hq-e04b1r2a}
W=$SP/work_${NAME}
IMG=rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
mkdir -p $W
rsync -a --delete --exclude target $SRC/ $W/backend/ || exit 1
[ -n "${EXTRA_TESTS:-}" ] && cp $EXTRA_TESTS/*.rs $W/backend/tests/
[ -n "${MUTATE:-}" ] && (cd $W/backend && eval "$MUTATE")
# rsync -a keeps old mtimes; make cargo rebuild everything that may differ from the shared target
find $W/backend/src $W/backend/tests -name '*.rs' -exec touch {} +
chown -R 1000:1000 $W $SP/target $SP/cargohome
docker rm -f $NAME >/dev/null 2>&1
cat > $W/inner.sh <<INNER
set -u
cd /work
export CARGO_HOME=/cargohome HOME=/tmp CARGO_TARGET_DIR=/target AHQ_SURREAL_BIN=/surreal POC07_SURREAL_BIN=/surreal
$1
INNER
docker run --rm --name $NAME --label agent-hq.task=AHQ-E04-B1-R2A --user 1000:1000 --cpus 4 --memory 8g --memory-swap 8g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges \
  -v $W/backend:/work -v $SP/target:/target -v $SP/cargohome:/cargohome -v $SP/surreal/surreal:/surreal:ro -v $W/inner.sh:/inner.sh:ro $IMG bash /inner.sh
