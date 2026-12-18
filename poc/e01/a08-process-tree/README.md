# Agent HQ POC — Session-Owned Process-Tree Lifecycle (AHQ-E01-A08)

Technical feasibility experiment only. Proves session-owned process-tree
lifecycle on Linux: spawn isolation (tokio via pre-exec `setsid`, PTY via
portable-pty session leader readback), `/proc` census by SID, verified
per-process signalling via pidfd, a graceful→force cancellation state
machine, explicit direct-child reaping, and separate terminal predicates
for session emptiness, EOF, and IO-worker join. No subreaper, no cgroup,
no blind process-group signalling as the primary path.

See `AHQ-E01-A08.1-PROCESS-TREE-DISCOVERY.md` for the discovery
investigation and `AHQ-E01-A08.1-R01` review conclusions this implements
(Option A: process-group/session ownership for cooperative descendants;
`setsid` escape is outside containment and is proven as a boundary by T11).

Structure:

- `src/procfs.rs` — `/proc/<pid>/stat` parser (comm-safe) + SID census.
- `src/pidfd.rs` — pidfd open/send-signal with identity re-verification.
- `src/session.rs` — `OwnedSession`: spawn (tokio setsid / PTY posture),
  `/proc` readback verification, known-descendant registry.
- `src/cancellation.rs` — cancellation state machine and the four
  independent terminal predicates.
- `src/io.rs` — tokio pipe drains (bounded, resumable), PTY polling reader
  with cancellation flag, `BoundedWriter` (worker thread, joined).
- `src/bin/fixture.rs` — synthetic tree fixture (modes: `park`,
  `park-write`, `ignore-term`, `pgid-escape`, `branch`, `branch-pgid`,
  `tree1`, `tree1-write`, `tree2`, `orphan`, `ignore-tree`,
  `setpgid-tree`, `setsid-tree`, `partial-fail`), ready-file synchronised.
- `tests/process_tree.rs` — T01–T12 as specified in the discovery review.

No `Cargo.lock` exists yet. It is generated in A08.2 Phase 1 below and copied
back to this directory. Compilation and all tests have **not** been run yet
(A08.2 prepared source only). A04–A07 POCs and lockfiles are untouched, as is
the A08.1 discovery document.

## Administrator execution procedure (A08.2)

```bash
cd /usr/local/share/ai-projects/agent-living-hq
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-A08.2"

# Phase 0 — preflight (stop if available disk < 40 GiB or the A08 volume exists):
hostname; docker context show; free -h; df -h /var/lib/docker
docker image inspect "$RUST_IMAGE" --format 'Id={{.Id}} RepoDigests={{.RepoDigests}} Os={{.Os}} Arch={{.Architecture}} Size={{.Size}}'
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'command -v stty && stty --version'
docker volume ls | grep agent-hq-e01-a08-work || echo "volume absent: ok"
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock poc/e01/a08-process-tree/AHQ-E01-A08.1-PROCESS-TREE-DISCOVERY.md
docker ps -a --format '{{.Names}}' | wc -l; docker ps --format '{{.Names}}' | wc -l

# Phase 1 — dependency acquisition (network authorized for this phase only):
docker volume create --label "$LABEL" agent-hq-e01-a08-work
docker volume inspect agent-hq-e01-a08-work --format '{{.Name}} {{json .Labels}}'
# Ownership prep only (--rm, network none, volume only; create dirs BEFORE chown;
# sole extra capability is CHOWN which chown itself requires):
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-a08-work,dst=/workspace \
  --cap-drop ALL --cap-add CHOWN --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" \
  -c 'mkdir -p /workspace/tmp /workspace/target && chown -R 1000:1000 /workspace'
# Transfer source via tar stdin (extracted as uid 1000):
tar -C poc/e01/a08-process-tree -cf - . | docker run -i --rm --pull=never --network none \
  --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a08-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'tar -xf - -C /workspace'
FETCH_NAME="agent-hq-e01-a08-fetch-$(date +%s)"
FETCH_CID=$(docker create --name "$FETCH_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a08-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch --locked'
docker exec "$FETCH_CID" sh -c 'ls -l /workspace/Cargo.lock && sha256sum /workspace/Cargo.lock && du -sh /workspace/.cargo'
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/a08-process-tree/Cargo.lock
sha256sum poc/e01/a08-process-tree/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"
# Volume retained for Phase 2. On fetch failure: stop and report; do not change versions.

# Phase 2 — offline compilation + process-tree tests (network none; pidfd
# availability under the container seccomp profile is proven by the tests
# themselves failing closed if SYS_pidfd_open/send_signal are unavailable):
TEST_NAME="agent-hq-e01-a08-test-$(date +%s)"
TEST_CID=$(docker run -d --name "$TEST_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a08-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --env CARGO_NET_OFFLINE=true \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'cd /workspace && cargo test --locked --offline -- --nocapture')
echo "TEST_CID=$TEST_CID"
docker inspect "$TEST_CID" --format 'Name={{.Name}} Status={{.State.Status}} User={{.Config.User}} NetworkMode={{.HostConfig.NetworkMode}} Memory={{.HostConfig.Memory}} MemorySwap={{.HostConfig.MemorySwap}} NanoCpus={{.HostConfig.NanoCpus}} PidsLimit={{.HostConfig.PidsLimit}} ReadonlyRootfs={{.HostConfig.ReadonlyRootfs}} CapDrop={{.HostConfig.CapDrop}} SecurityOpt={{.HostConfig.SecurityOpt}} Restart={{.HostConfig.RestartPolicy.Name}} Ports={{.HostConfig.PortBindings}} Mounts={{json .Mounts}} Labels={{json .Config.Labels}}'
WAIT_OUT=$(timeout 900 docker wait "$TEST_CID"); echo "container_exit=$WAIT_OUT"
docker logs "$TEST_CID"
# Expected: Finished; all 12 tests ok (t01..t12); test result: ok. 12 passed;
# container_exit=0. T11 is expected to prove the escape boundary (escapee
# survives session cancellation, then is cleaned separately by the harness).

# Phase 3 — cleanup (experiments only; no prune):
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a08-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'du -sh /workspace /workspace/.cargo /workspace/target'
docker rm "$TEST_CID"
docker volume rm agent-hq-e01-a08-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker volume ls | grep agent-hq-e01-a08-work || echo "volume absent: ok"
df -h /var/lib/docker
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock poc/e01/a08-process-tree/AHQ-E01-A08.1-PROCESS-TREE-DISCOVERY.md poc/e01/a08-process-tree/Cargo.lock
```

## Resources and lifecycle

| Resource | Location | Ownership | Lifecycle |
|---|---|---|---|
| Source copy | Volume `/workspace` (from tar stdin) | uid/gid 1000 | Deleted with volume |
| Cargo registry cache | Volume `/workspace/.cargo` | 1000:1000 | Phase 1 (network), reused offline Phase 2, deleted with volume |
| Cargo.lock | Volume `/workspace/Cargo.lock`, copied back to `poc/e01/a08-process-tree/Cargo.lock` | 1000:1000 in volume | Generated Phase 1; host copy remains in repo |
| Build artifacts | Volume `/workspace/target` | 1000:1000 | Deleted with volume (A07 measured 295M total workspace) |
| Tmp dirs | Volume `/workspace/tmp` | 1000:1000 | Deleted with volume |
| Containers | Fetch + test, limits 2 vCPU / 4 GiB / swap 4 GiB / PID 128 | uid 1000 (chown helper is a separate `--rm` admin prep only) | Removed after each phase |
| Disk | Volume content measured with `du`; require ≥40 GiB free after cleanup | — | `docker volume rm` frees it |

Cleanup strategy in tests: every spawned tree is owned through its
`OwnedSession` handle; cancellation signals only verified identities via
pidfd, the direct child is always reaped through its owned handle, IO
workers are finished/stopped and joined before assertions, and the four
terminal predicates (direct reaped / session empty / IO EOF / workers
joined) are evaluated independently — none is inferred from another.
