#!/bin/bash
# Disposable, cap-dropped Rust container (R2B). Only src/, tests/ and the Cargo files are copied;
# the project tree is never mounted.
# usage: SP=/tmp/claude-0/-usr-local-share-ai-projects-agent-living-hq/c9074121-8037-591c-bf59-3b2b7c7e2c8b/scratchpad [NAME=x] [SRC=backend dir] [TARGET=dir] [EXTRA_TESTS=dir] [MUTATE=cmd] run.sh "<cmd in /work>"
SP=${SP:?}
SRC=${SRC:-/usr/local/share/ai-projects/agent-living-hq/backend}
NAME=${NAME:-ahq-r2b}
W=$SP/work_$NAME
T=${TARGET:-$SP/target}
IMG=rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
mkdir -p "$W/backend" "$T" "$SP/cargohome"
rsync -a --delete "$SRC/src" "$SRC/tests" "$SRC/Cargo.toml" "$SRC/Cargo.lock" "$W/backend/" || exit 1
[ -n "${EXTRA_TESTS:-}" ] && cp "$EXTRA_TESTS"/*.rs "$W/backend/tests/"
if [ -n "${MUTATE:-}" ]; then (cd "$W/backend" && eval "$MUTATE") || { echo MUTATION_NOT_APPLIED; exit 9; }; fi
# rsync keeps old mtimes: make cargo rebuild whatever may differ from the shared target
find "$W/backend/src" "$W/backend/tests" -name '*.rs' -exec touch {} +
cat > "$W/inner.sh" <<INNER
set -u
cd /work
export CARGO_HOME=/cargohome HOME=/tmp CARGO_TARGET_DIR=/target CARGO_INCREMENTAL=0
export AHQ_SURREAL_BIN=/surreal POC07_SURREAL_BIN=/surreal
par() { # run each test target at the same time; one log per target
  mkdir -p /work/l; rm -f /work/l/*
  for t in "\$@"; do n=\$(echo "\$t" | tr -d ' -'); (cargo test --locked \$t > /work/l/\$n.log 2>&1; echo "exit=\$?" >> /work/l/\$n.log) & done; wait
  for f in /work/l/*.log; do echo "== \$(basename \$f)"; grep -E "test result|FAILED|panicked|exit=|^error" \$f; done
}
ALL=("--lib" "--bins" "--test ancestry" "--test cancel_safety" "--test foundation" "--test registry" "--test sessions" "--test streaming")
$1
INNER
chown -R 1000:1000 "$W" "$T" "$SP/cargohome"
docker run --rm --name "$NAME" --label agent-hq.task=AHQ-E04-B1-R2C --user 1000:1000 --cpus ${CPUS:-8} --memory 8g --memory-swap 8g --pids-limit 2048 --cap-drop ALL --security-opt no-new-privileges \
  -v "$W/backend:/work" -v "$T:/target" -v "$SP/cargohome:/cargohome" -v "$SP/surreal/surreal:/surreal:ro" -v "$W/inner.sh:/inner.sh:ro" $IMG bash /inner.sh
