# Agent HQ POC — Minimal PTY Integration (AHQ-E01-A07)

Technical feasibility experiment only. Proves the PTY transport primitive:
master/slave allocation, a direct child attached to the slave, interactive
input/output through the master, terminal resize observed inside the child,
and explicit child termination/reaping. It does not prove compatibility with
any particular interactive CLI.

- `src/main.rs` — demo: allocate an 80x24 PTY, spawn `fixture echo`, send
  `AGENT_HQ_PTY_PING`, print the reply and exit status.
- `src/bin/fixture.rs` — synthetic fixture with deterministic modes:
  - `echo`: read one line, print `AGENT_HQ_PTY_REPLY=<line>`, exit 0.
  - `resize`: print `AGENT_HQ_PTY_READY`, wait for a query line, report the
    size observed inside the child via `stty size` as
    `AGENT_HQ_PTY_SIZE=<cols>x<rows>`, exit 0.
  - `hold`: switch stdin to raw mode (`stty raw -echo`), then park without
    reading — it remains running until the parent terminates it through its
    owned handle. (A canonical-mode reader would drain/discard oversized
    input instead of letting a master write block; raw mode plus no reader
    makes the input queue fill deterministically.)
- `tests/pty.rs` — three integration tests over real PTY allocation and a
  real spawned fixture process (see bounds below).

PTY characteristics to note when reading output: stdout and stderr are
combined on the one terminal stream (there are no separate streams as with
pipes), input is echoed by the terminal line discipline, `\n` is translated
to `\r\n` on output, and on Linux a master read returns `EIO` after the
slave side is fully closed and buffered output is drained — the tests treat
that exactly like EOF. All master writes go through a bounded worker
(5s reply timeout): on timeout the child is terminated first, which closes
the slave side and unblocks the write with EIO, then the worker is joined —
no detached threads. The resize test proves the child observes the new
120x40 size when it queries `stty size`; it does not prove SIGWINCH delivery
or handling (the fixture installs no signal handler).

Bounds: startup/readiness 10s, write immediate small lines, output receive
10s, resize verification 5s, controlled timeout 300ms, termination/reap 5s.
A fourth test (`blocked_write_times_out_and_recovers`) verifies the
BoundedWriter timeout/recovery lifecycle deterministically with a blocking
test-double writer (signals write entry, blocks on a Condvar until explicit
release — no sleep, no subprocess): the 5s timeout must fire while the
underlying write is provably still in progress, release then lets the write
complete, and `shutdown()` joins the worker. Actual A07.2 PTY findings are
preserved and not overclaimed: on this kernel a 64 KiB master write
*completed without blocking* in both canonical mode (line-reader fixture)
and raw-park mode (no reader), so there is no evidence of PTY master-write
backpressure here, and the test double does **not** prove that terminating
a child unblocks a real PTY writer. The PTY reader treats Ok(0)
and Linux EIO (os error 5) as expected EOF, retries Interrupted, and
propagates every other read error to the test as a failure.
Every spawned child is reaped through its owned handle before assertions;
reader threads end when the slave side closes.

No `Cargo.lock` exists yet. It is generated in A07.2 Phase 1 below and copied
back to this directory. Compilation and the PTY tests have **not** been run
yet (A07.1 prepared source only). A04/A05/A06 POCs and lockfiles are untouched.

## Administrator execution procedure (A07.2)

```bash
cd /usr/local/share/ai-projects/agent-living-hq
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-A07.2"

# Phase 0 — preflight (stop if available disk < 40 GiB or the A07 volume exists):
hostname; docker context show; free -h; df -h /var/lib/docker
docker image inspect "$RUST_IMAGE" --format 'Id={{.Id}} RepoDigests={{.RepoDigests}} Os={{.Os}} Arch={{.Architecture}} Size={{.Size}}'
# F04: stty must exist inside the verified image (checked in-image, not on host).
# If absent: STOP — do not apt install, substitute the image, or change the fixture.
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'command -v stty && stty --version'
docker volume ls | grep agent-hq-e01-a07-work || echo "volume absent: ok"
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock poc/e01/a06-child-process/Cargo.lock

# Phase 1 — dependency acquisition (network authorized for this phase only):
docker volume create --label "$LABEL" agent-hq-e01-a07-work
docker volume inspect agent-hq-e01-a07-work --format '{{.Name}} {{json .Labels}}'
# Ownership prep only (--rm, network none, volume only; create dirs BEFORE chown;
# sole extra capability is CHOWN which chown itself requires):
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-a07-work,dst=/workspace \
  --cap-drop ALL --cap-add CHOWN --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" \
  -c 'mkdir -p /workspace/tmp /workspace/target && chown -R 1000:1000 /workspace'
# Transfer source via tar stdin (extracted as uid 1000):
tar -C poc/e01/a07-pty -cf - . | docker run -i --rm --pull=never --network none \
  --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a07-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'tar -xf - -C /workspace'
FETCH_NAME="agent-hq-e01-a07-fetch-$(date +%s)"
FETCH_CID=$(docker create --name "$FETCH_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a07-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch --locked'
docker exec "$FETCH_CID" sh -c 'ls -l /workspace/Cargo.lock && sha256sum /workspace/Cargo.lock && du -sh /workspace/.cargo'
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/a07-pty/Cargo.lock
sha256sum poc/e01/a07-pty/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"
# Volume retained for Phase 2. On fetch failure: stop and report; do not change versions.

# Phase 2 — offline compilation + actual PTY tests (network none):
TEST_NAME="agent-hq-e01-a07-test-$(date +%s)"
TEST_CID=$(docker run -d --name "$TEST_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a07-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --env CARGO_NET_OFFLINE=true \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'cd /workspace && cargo test --locked --offline -- --nocapture')
echo "TEST_CID=$TEST_CID"
docker inspect "$TEST_CID" --format 'Name={{.Name}} Status={{.State.Status}} User={{.Config.User}} NetworkMode={{.HostConfig.NetworkMode}} Memory={{.HostConfig.Memory}} MemorySwap={{.HostConfig.MemorySwap}} NanoCpus={{.HostConfig.NanoCpus}} PidsLimit={{.HostConfig.PidsLimit}} ReadonlyRootfs={{.HostConfig.ReadonlyRootfs}} CapDrop={{.HostConfig.CapDrop}} SecurityOpt={{.HostConfig.SecurityOpt}} Restart={{.HostConfig.RestartPolicy.Name}} Ports={{.HostConfig.PortBindings}} Mounts={{json .Mounts}} Labels={{json .Config.Labels}}'
WAIT_OUT=$(timeout 900 docker wait "$TEST_CID"); echo "container_exit=$WAIT_OUT"
docker logs "$TEST_CID"
# Expected: Finished; interactive_echo_over_pty ok; terminal_resize_seen_by_child ok;
# pty_hold_cleanup ok; blocked_write_times_out_and_recovers ok;
# test result: ok. 4 passed; container_exit=0.
# Resize evidence scope: PROVEN by the test is that the child observes 120x40
# (via stty size) after the parent resize. NOT proven: that the child received
# or handled SIGWINCH (the fixture installs no signal handler).

# Phase 3 — cleanup (experiments only; no prune):
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a07-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'du -sh /workspace /workspace/.cargo /workspace/target'
docker rm "$TEST_CID"
docker volume rm agent-hq-e01-a07-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker volume ls | grep agent-hq-e01-a07-work || echo "volume absent: ok"
df -h /var/lib/docker
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock
```

## Resources and lifecycle

| Resource | Location | Ownership | Lifecycle |
|---|---|---|---|
| Source copy | Volume `/workspace` (from tar stdin) | uid/gid 1000 | Deleted with volume |
| Cargo registry cache | Volume `/workspace/.cargo` | 1000:1000 | Phase 1 (network), reused offline Phase 2, deleted with volume |
| Cargo.lock | Volume `/workspace/Cargo.lock`, copied back to `poc/e01/a07-pty/Cargo.lock` | 1000:1000 in volume | Generated Phase 1; host copy remains in repo |
| Build artifacts | Volume `/workspace/target` | 1000:1000 | Deleted with volume (A06 measured 212M total workspace) |
| Tmp dirs | Volume `/workspace/tmp` | 1000:1000 | Deleted with volume |
| Containers | Fetch + test, limits 2 vCPU / 4 GiB / swap 4 GiB / PID 128 | uid 1000 (chown helper is a separate `--rm` admin prep only) | Removed after each phase |
| Disk | Volume content measured with `du`; require ≥40 GiB free after cleanup | — | `docker volume rm` frees it |
