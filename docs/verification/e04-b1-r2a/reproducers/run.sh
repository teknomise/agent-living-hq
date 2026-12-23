#!/bin/bash
# Reusable reproducer runner (review E04-B1). Copies the repo backend + review/*.rs tests into a
# scratch dir and runs a command in a disposable, cap-dropped Rust container.
# usage: SP=<scratchpad> run.sh "<command run in /work>"
SP=${SP:?}
REV=$SP/review-e04-b1
IMG=rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
rsync -a --delete --exclude target /usr/local/share/ai-projects/agent-living-hq/backend/ $SP/work/backend/ || exit 1
cp $REV/tests/*.rs $SP/work/backend/tests/ 2>/dev/null
[ -n "${MUTATE:-}" ] && (cd $SP/work/backend && eval "$MUTATE")
chown -R 1000:1000 $SP/work $SP/target $SP/cargohome
docker rm -f agent-hq-e04b1r1 >/dev/null 2>&1
cat > $SP/inner.sh <<INNER
set -u
cd /work
export CARGO_HOME=/cargohome HOME=/tmp CARGO_TARGET_DIR=/target AHQ_SURREAL_BIN=/surreal POC07_SURREAL_BIN=/surreal
$1
INNER
docker run --rm --name agent-hq-e04b1r1 --label agent-hq.task=AHQ-E04-B1-R1 --user 1000:1000 --cpus 4 --memory 8g --memory-swap 8g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges \
  -v $SP/work/backend:/work -v $SP/target:/target -v $SP/cargohome:/cargohome -v $SP/surreal/surreal:/surreal:ro -v $SP/inner.sh:/inner.sh:ro $IMG bash /inner.sh
