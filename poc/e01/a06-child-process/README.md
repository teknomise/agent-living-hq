# Agent HQ POC — Minimal Child-Process Lifecycle (AHQ-E01-A06)

Technical feasibility experiment only. Not an Agent HQ session manager.

- `src/lib.rs` — spawn captured child via `tokio::process::Command`
  (explicit exe + args, no shell), PID observation, `try_wait` running-state
  checks, bounded `collect` (concurrent stdout/stderr draining, 10s bound,
  borrowed child handle), and bounded `ensure_reaped` (kill + wait, 5s bound)
  cleanup. Timeout/error paths terminate and reap explicitly and return
  errors; `kill_on_drop` is only a fallback.
- `src/main.rs` — tiny demo: spawns the sibling `fixture` binary in `ok` mode
  and prints pid, exit code, stdout, and stderr.
- `src/bin/fixture.rs` — synthetic deterministic fixture:
  - `ok`: stdout `AGENT_HQ_CHILD_STDOUT_OK`, stderr `AGENT_HQ_CHILD_STDERR_OK`, exit 0.
  - `fail`: stdout `AGENT_HQ_CHILD_NONZERO`, stderr `AGENT_HQ_CHILD_EXPECTED_ERROR`, exit 7.
  - `hold`: blocks reading a stdin line (deterministic running state), then behaves like `ok`.
- `tests/child_process.rs` — three integration tests over the real spawned
  fixture processes: success lifecycle, nonzero lifecycle, and
  timeout-triggered cleanup of the direct child (kill + reap, asserted).

No `Cargo.lock` exists yet. It is generated in A06.2 Phase 1 below and copied
back to this directory. Compilation and the lifecycle tests have **not** been
run yet (A06.1 prepared source only). A04/A05 POCs and lockfiles are untouched.

PID is treated only as process observation metadata, never as a durable
session identity. Cleanup always acts on the owned `tokio::process::Child`
handle (kill + wait), never on a bare PID.

## Administrator execution procedure (A06.2)

```bash
cd /usr/local/share/ai-projects/agent-living-hq
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-A06.2"

# Phase 0 — preflight (stop if available disk < 40 GiB or the A06 volume exists):
hostname; docker context show; free -h; df -h /var/lib/docker
docker image inspect "$RUST_IMAGE" --format 'Id={{.Id}} RepoDigests={{.RepoDigests}} Os={{.Os}} Arch={{.Architecture}} Size={{.Size}}'
docker volume ls | grep agent-hq-e01-a06-work || echo "volume absent: ok"
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock

# Phase 1 — dependency acquisition (network authorized for this phase only):
docker volume create --label "$LABEL" agent-hq-e01-a06-work
docker volume inspect agent-hq-e01-a06-work --format '{{.Name}} {{json .Labels}}'
# Ownership prep only (--rm, network none, volume only; create dirs BEFORE chown;
# sole extra capability is CHOWN which chown itself requires):
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-a06-work,dst=/workspace \
  --cap-drop ALL --cap-add CHOWN --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" \
  -c 'mkdir -p /workspace/tmp /workspace/target && chown -R 1000:1000 /workspace'
# Transfer source via tar stdin (extracted as uid 1000):
tar -C poc/e01/a06-child-process -cf - . | docker run -i --rm --pull=never --network none \
  --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a06-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'tar -xf - -C /workspace'
FETCH_NAME="agent-hq-e01-a06-fetch-$(date +%s)"
FETCH_CID=$(docker create --name "$FETCH_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a06-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch --locked'
docker exec "$FETCH_CID" sh -c 'ls -l /workspace/Cargo.lock && sha256sum /workspace/Cargo.lock && du -sh /workspace/.cargo'
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/a06-child-process/Cargo.lock
sha256sum poc/e01/a06-child-process/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"
# Volume retained for Phase 2. On fetch failure: stop and report; do not change versions.

# Phase 2 — offline compilation + actual child-process tests (network none):
TEST_NAME="agent-hq-e01-a06-test-$(date +%s)"
TEST_CID=$(docker run -d --name "$TEST_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a06-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --env CARGO_NET_OFFLINE=true \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'cd /workspace && cargo test --locked --offline -- --nocapture')
echo "TEST_CID=$TEST_CID"
docker inspect "$TEST_CID" --format 'Name={{.Name}} Status={{.State.Status}} User={{.Config.User}} NetworkMode={{.HostConfig.NetworkMode}} Memory={{.HostConfig.Memory}} MemorySwap={{.HostConfig.MemorySwap}} NanoCpus={{.HostConfig.NanoCpus}} PidsLimit={{.HostConfig.PidsLimit}} ReadonlyRootfs={{.HostConfig.ReadonlyRootfs}} CapDrop={{.HostConfig.CapDrop}} SecurityOpt={{.HostConfig.SecurityOpt}} Restart={{.HostConfig.RestartPolicy.Name}} Ports={{.HostConfig.PortBindings}} Mounts={{json .Mounts}} Labels={{json .Config.Labels}}'
WAIT_OUT=$(timeout 900 docker wait "$TEST_CID"); echo "container_exit=$WAIT_OUT"
docker logs "$TEST_CID"
# Expected: Finished; successful_child_lifecycle ok; nonzero_child_lifecycle ok;
# failed_path_cleanup ok; test result: ok. 3 passed; container_exit=0.

# Phase 3 — cleanup (experiments only; no prune):
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a06-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'du -sh /workspace /workspace/.cargo /workspace/target'
docker rm "$TEST_CID"
docker volume rm agent-hq-e01-a06-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker volume ls | grep agent-hq-e01-a06-work || echo "volume absent: ok"
df -h /var/lib/docker
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock poc/e01/a06-child-process/Cargo.lock
```

## Resources and lifecycle

| Resource | Location | Ownership | Lifecycle |
|---|---|---|---|
| Source copy | Volume `/workspace` (from tar stdin) | uid/gid 1000 | Deleted with volume |
| Cargo registry cache | Volume `/workspace/.cargo` | 1000:1000 | Phase 1 (network), reused offline Phase 2, deleted with volume |
| Cargo.lock | Volume `/workspace/Cargo.lock`, copied back to `poc/e01/a06-child-process/Cargo.lock` | 1000:1000 in volume | Generated Phase 1; host copy remains in repo |
| Build artifacts | Volume `/workspace/target` | 1000:1000 | Deleted with volume (A05 measured 510M total workspace) |
| Tmp dirs | Volume `/workspace/tmp` | 1000:1000 | Deleted with volume |
| Containers | Fetch + test, limits 2 vCPU / 4 GiB / swap 4 GiB / PID 128 | uid 1000 (chown helper is a separate `--rm` admin prep only) | Removed after each phase |
| Disk | Volume content measured with `du`; require ≥40 GiB free after cleanup | — | `docker volume rm` frees it |

Cleanup strategy in tests: every spawned child is owned as a
`tokio::process::Child` handle and kept borrowed until its lifecycle is
fully reaped. Success paths are reaped by bounded `collect`; the timeout
path keeps the taken stdin handle open (so `wait()` cannot fake an EOF
release), proves the controlled timeout and still-running state, then
reaps via `ensure_reaped` (start_kill + bounded wait) before dropping
stdin. Assertions run only after reaping, cleanup failures are returned
as errors (never PASS), and `kill_on_drop(true)` is a final safety net.
