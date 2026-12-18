# AHQ-E01-POC01.1 — Administrator Runbook (Integrated Rust Core)

Source-stage handoff. Runtime verification is executed by the
administrator on `tmserver22` with the proven disposable-container
pattern. The agent never runs Docker. Paste each phase's full output
back to the agent.

- Binaries: `agent-hq-server` (Control Plane), `agent-hq-executor`,
  `poc-fixture` (synthetic workload only; no OpenCode/provider).
- Flow: HTTP client → CP (`agent-hq-server`, Axum HTTP/WebSocket) →
  authenticated Unix-socket IPC (A09 Option B: SO_PEERCRED + uid +
  pid/starttime pin re-read per connection, durable ledger,
  DISPATCH_ATTEMPTED before spawn, at-most-once) → Executor →
  PTY session-owned process tree (A08) → output/status via IPC query
  → CP HTTP/WS back to the client.
- Option A (cgroup anchoring) is **not** used or claimed.
- Tests: `tests/integration.rs` T01–T05 (see SOURCE-REPORT test matrix).

## Phase 0 — Preflight (host, read-only)

```bash
cd /usr/local/share/ai-projects/agent-living-hq
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-POC01.1"
hostname; docker context show; df -h /var/lib/docker | tail -n 1
docker image inspect "$RUST_IMAGE" --format 'Id={{.Id}} Os={{.Os}}/{{.Architecture}} Size={{.Size}}'
docker volume ls | grep agent-hq-e01-poc01-work || echo "volume absent: ok"
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker ps -a --format '{{.Names}}' | wc -l
git status --porcelain; git rev-parse HEAD
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock \
  poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock \
  poc/e01/a08-process-tree/Cargo.lock poc/e01/a09-ipc/Cargo.lock
```

## Phase 1 — Dependency acquisition + lockfile + build (networked fetch only)

```bash
docker volume create --label "$LABEL" agent-hq-e01-poc01-work
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-poc01-work,dst=/workspace \
  --cap-drop ALL --cap-add CHOWN --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" \
  -c 'mkdir -p /workspace/tmp /workspace/target /workspace/poc01run && chown -R 1000:1000 /workspace'
tar -C poc/e01/poc-01-rust-core -cf - . | docker run -i --rm --pull=never --network none \
  --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc01-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'tar -xf - -C /workspace'
FETCH_CID=$(docker create --name "agent-hq-e01-poc01-fetch-$(date +%s)" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc01-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch --locked && cargo build --locked > build.log 2>&1; echo BUILD_EXIT=$?; grep "^error" build.log | head -n 20; ls -lh target/debug/agent-hq-server target/debug/agent-hq-executor target/debug/poc-fixture'
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/poc-01-rust-core/Cargo.lock
docker cp "$FETCH_CID":/workspace/build.log poc/e01/poc-01-rust-core/build.log
sha256sum poc/e01/poc-01-rust-core/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"
```

If the build fails, paste `build.log` (already copied into the repo) —
one directed remediation round (POC01.1 §9). Do not start Phase 2 on a
failed build.

## Phase 2 — Offline integration suite (foreground; run serially)

```bash
docker run --rm --pull=never --name agent-hq-e01-poc01-test --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc01-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --env CARGO_NET_OFFLINE=true --cap-drop ALL \
  --security-opt no-new-privileges:true \
  --entrypoint /bin/bash "$RUST_IMAGE" -c '
    set -o pipefail
    cd /workspace
    cargo test --locked --offline --test integration -- --test-threads=1 --nocapture 2>&1 | tee /workspace/poc01run/test-output.txt
    echo TEST_EXIT=${PIPESTATUS[0]}
  '
echo "phase2_container_exit=$?"

docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc01-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c '
    grep -E "^(T0[1-5] (PASS|FAIL)|RESOURCE_T05|test result|TEST_EXIT)" /workspace/poc01run/test-output.txt || true
    du -sh /workspace/poc01run /workspace/target/debug 2>/dev/null || true
    ls -lh /workspace/poc01run/
  '
docker run --rm --pull=never --network none --user 1000:1000 \
  --mount type=volume,src=agent-hq-e01-poc01-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/cat "$RUST_IMAGE" /workspace/poc01run/test-output.txt \
  > poc/e01/poc-01-rust-core/poc01-test-output.txt
wc -l poc/e01/poc-01-rust-core/poc01-test-output.txt
```

Expected: `T01 PASS` … `T05 PASS`, `RESOURCE_T05 …` line, cargo
`test result: ok`, `TEST_EXIT=0`. Paste the full output. On any FAIL,
paste as-is before any rerun.

## Phase 2b — Distinct-UID verification (only after Phase 2 passes)

CP as uid 1001, Executor as uid 1002, shared group 3000
(`agent-hq-ipc`), IPC dir `0710`, socket `0660`. The CP identity pin
file lives in a CP-owned directory with mode `0644` so the Executor
(uid 1002) can re-read it per connection, exactly as in A09 Phase 2b.

```bash
docker run --rm --pull=never --name agent-hq-e01-poc01-uid --label "$LABEL" \
  --network none --cap-drop ALL \
  --cap-add CHOWN --cap-add SETUID --cap-add SETGID --cap-add DAC_OVERRIDE --cap-add FOWNER \
  --mount type=volume,src=agent-hq-e01-poc01-work,dst=/workspace \
  --entrypoint /bin/sh "$RUST_IMAGE" -c '
    set -u
    groupadd -g 3000 agent-hq-ipc 2>/dev/null || true
    id agent-hq-cp >/dev/null 2>&1 || useradd -u 1001 -g agent-hq-ipc -M agent-hq-cp
    id agent-hq-executor >/dev/null 2>&1 || useradd -u 1002 -g agent-hq-ipc -M agent-hq-executor
    R=/workspace/poc01-uid
    mkdir -p $R/ipc $R/state $R/cp
    chown 1002:3000 $R/ipc $R/state
    chmod 0710 $R/ipc
    chown 1001:3000 $R/cp
    chmod 0711 $R/cp
    chmod 0755 /workspace/target /workspace/target/debug
    chmod 0755 /workspace/target/debug/poc-fixture /workspace/target/debug/agent-hq-executor /workspace/target/debug/agent-hq-server
    ls -ld /workspace /workspace/target /workspace/target/debug /workspace/target/debug/poc-fixture
    runuser -u agent-hq-executor -- /workspace/target/debug/poc-fixture echo </dev/null || echo "manual fixture exec as uid1002 exit=$?"
    runuser -u agent-hq-executor -- env \
      POC01_SOCKET_DIR=$R/ipc \
      POC01_LEDGER_PATH=$R/state/ledger.jsonl \
      POC01_EXTERNAL_EPOCH_PATH=$R/state/epoch.txt \
      POC01_CP_IDENTITY_FILE=$R/cp/cp.identity \
      POC01_FIXTURE_BIN=/workspace/target/debug/poc-fixture \
      POC01_READY_FILE=$R/executor.ready \
      POC01_SPAWN_COUNT_FILE=$R/state/spawn-count.txt \
      POC01_ALLOW_UNVERIFIED_CGROUP=1 \
      /workspace/target/debug/agent-hq-executor >$R/executor.log 2>&1 &
    EXPID=$!
    i=0; while [ ! -f $R/executor.ready ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i+1)); done
    ls -ld $R/ipc; ls -l $R/ipc/executor.sock
    runuser -u agent-hq-cp -- env \
      POC01_HTTP_PORT=18081 \
      POC01_SOCKET_DIR=$R/ipc \
      POC01_CP_IDENTITY_FILE=$R/cp/cp.identity \
      /workspace/target/debug/agent-hq-server >$R/server.log 2>&1 &
    CPID=$!
    sleep 1
    cat $R/cp/cp.identity
    ls -l $R/cp/cp.identity
    /workspace/target/debug/agent-hq-server http-probe 18081 GET /healthz ""
    echo "--- spawn echo via CP uid1001 -> Executor uid1002 ---"
    /workspace/target/debug/agent-hq-server http-probe 18081 POST /executions "{\"fixture_mode\":\"echo\",\"idempotency_key\":\"uidprobe-1\"}"
    kill $CPID $EXPID 2>/dev/null || true
    sleep 0.5
    echo "spawn-count-file:"; cat $R/state/spawn-count.txt 2>/dev/null || echo absent
  '
```

Expected evidence: `drwx--x--- … agent-hq-executor agent-hq-ipc` on the
IPC dir, `srw-rw---- … agent-hq-executor agent-hq-ipc` on the socket,
HTTP 200 from `/healthz`, spawn response `201`-equivalent body with a
`session_id` and `ok:true` (raw `http-probe` prints status line + body),
spawn-count file `1`. If the distinct-UID phase cannot run in the
disposable environment, record it as **BLOCKED** — do not substitute a
mock (the same-uid T01–T05 tests already prove pid/starttime pinning;
Phase 2b additionally proves kernel uid/gid permission enforcement).

Note on the pin directory mode: `$R/cp` must be `0711`, not `0700` —
the CP (uid 1001) writes its pin file there, and the Executor
(uid 1002) must be able to traverse the directory to re-read the pin
on every connection (`--x` for others grants traversal without
listing). A `0700` CP-owned directory makes the Executor's pin read
fail with EACCES and every peer is (correctly, fail-closed) rejected.

## Cleanup (after evidence is copied out)

```bash
docker volume rm agent-hq-e01-poc01-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker volume ls | grep agent-hq-e01-poc01-work || echo "volume absent: ok"
pgrep -a agent-hq || echo "no agent-hq process on host: ok"
df -h /var/lib/docker | tail -n 1
docker ps -a --format '{{.Names}}' | wc -l
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock \
  poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock \
  poc/e01/a08-process-tree/Cargo.lock poc/e01/a09-ipc/Cargo.lock \
  poc/e01/poc-01-rust-core/Cargo.lock
git status --porcelain; git rev-parse HEAD
```

No `docker prune` in any phase.

## Resource measurement methodology (T05)

Measured by the integration harness itself from `/proc` (no external
profilers): startup = spawn→ready-file (Executor) and spawn→first
HTTP 200 (CP); baseline RSS = `VmRSS` sum of CP+Executor before the
task; peak RSS = sampled `VmRSS` of the fixture root during a 1 s hold;
CPU = `/proc/<pid>/stat` utime+stime delta over the hold (USER_HZ=100);
peak PID count = Executor census-by-SID length during the task;
workspace bytes = recursive file-size walk of the test directory;
cleanup time = cancel POST → terminal query. One synthetic task on a
disposable container — **no production capacity claim** may be drawn
from these numbers.
