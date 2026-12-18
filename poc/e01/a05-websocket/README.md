# Agent HQ POC — Minimal Axum WebSocket Server (AHQ-E01-A05)

Technical feasibility experiment only. Not an Agent HQ backend implementation.

- `GET /ws` upgrades to WebSocket, echoes one text message back over the same
  connection, and handles close.
- Expected exchange: client sends `AGENT_HQ_WS_PING`, server replies
  `AGENT_HQ_WS_PING`.
- Binds `127.0.0.1`, port from `PORT` env (default 3000), graceful shutdown on Ctrl-C.
- Dependencies (exact pins, from crates.io): axum 0.8.9 (`tokio`, `ws`),
  tokio 1.54.2. Dev-only WebSocket client: tokio-tungstenite 0.30.0 +
  futures-util 0.3.34. MSRV max 1.85 < Rust 1.100.1.

No `Cargo.lock` exists yet. It is generated in A05.2 Phase 1 below and copied
back to this directory. Compilation and the WebSocket test have **not** been
run yet (A05.1 prepared source only). The A04 POC and its lockfile are untouched.

## Administrator execution procedure (A05.2)

```bash
cd /usr/local/share/ai-projects/agent-living-hq
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-A05.2"

# Phase 0 — preflight (stop if available disk < 40 GiB or the A05 volume exists):
hostname; docker context show; free -h; df -h /var/lib/docker
docker image inspect "$RUST_IMAGE" --format 'Id={{.Id}} RepoDigests={{.RepoDigests}} Os={{.Os}} Arch={{.Architecture}} Size={{.Size}}'
docker volume ls | grep agent-hq-e01-a05-work || echo "volume absent: ok"

# Phase 1 — dependency acquisition (network authorized for this phase only):
docker volume create --label "$LABEL" agent-hq-e01-a05-work
docker volume inspect agent-hq-e01-a05-work --format '{{.Name}} {{json .Labels}}'
# Ownership prep only (--rm, network none, volume only; create dirs BEFORE chown,
# sole extra capability is CHOWN which chown itself requires):
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-a05-work,dst=/workspace \
  --cap-drop ALL --cap-add CHOWN --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" \
  -c 'mkdir -p /workspace/tmp /workspace/target && chown -R 1000:1000 /workspace'
# Transfer source via tar stdin (extracted as uid 1000):
tar -C poc/e01/a05-websocket -cf - . | docker run -i --rm --pull=never --network none \
  --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a05-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'tar -xf - -C /workspace'
FETCH_NAME="agent-hq-e01-a05-fetch-$(date +%s)"
FETCH_CID=$(docker create --name "$FETCH_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a05-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch --locked'
docker exec "$FETCH_CID" sh -c 'ls -l /workspace/Cargo.lock && sha256sum /workspace/Cargo.lock && du -sh /workspace/.cargo'
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/a05-websocket/Cargo.lock
sha256sum poc/e01/a05-websocket/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"
# Volume retained for Phase 2. On fetch failure: stop and report the actual
# error; do not change dependency versions.

# Phase 2 — offline compilation + actual WebSocket test (network none):
TEST_NAME="agent-hq-e01-a05-test-$(date +%s)"
TEST_CID=$(docker run -d --name "$TEST_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a05-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --env CARGO_NET_OFFLINE=true \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'cd /workspace && cargo test --locked --offline')
echo "TEST_CID=$TEST_CID"
docker inspect "$TEST_CID" --format 'Name={{.Name}} Status={{.State.Status}} User={{.Config.User}} NetworkMode={{.HostConfig.NetworkMode}} Memory={{.HostConfig.Memory}} MemorySwap={{.HostConfig.MemorySwap}} NanoCpus={{.HostConfig.NanoCpus}} PidsLimit={{.HostConfig.PidsLimit}} ReadonlyRootfs={{.HostConfig.ReadonlyRootfs}} CapDrop={{.HostConfig.CapDrop}} SecurityOpt={{.HostConfig.SecurityOpt}} Restart={{.HostConfig.RestartPolicy.Name}} Ports={{.HostConfig.PortBindings}} Mounts={{json .Mounts}} Labels={{json .Config.Labels}}'
WAIT_OUT=$(timeout 900 docker wait "$TEST_CID"); echo "container_exit=$WAIT_OUT"
docker logs "$TEST_CID"
# Expected: Finished test profile; websocket_echo_over_actual_tcp ... ok;
# test result: ok. 1 passed; container_exit=0.

# Phase 3 — cleanup (experiments only; no prune):
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a05-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'du -sh /workspace /workspace/.cargo /workspace/target'
docker rm "$TEST_CID"
docker volume rm agent-hq-e01-a05-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker volume ls | grep agent-hq-e01-a05-work || echo "volume absent: ok"
df -h /var/lib/docker
sha256sum poc/e01/a05-websocket/Cargo.lock
```

## Resources and lifecycle

| Resource | Location | Ownership | Lifecycle |
|---|---|---|---|
| Source copy | Volume `/workspace` (from tar stdin) | uid/gid 1000 | Deleted with volume |
| Cargo registry cache | Volume `/workspace/.cargo` | 1000:1000 | Phase 1 (network), reused offline Phase 2, deleted with volume |
| Cargo.lock | Volume `/workspace/Cargo.lock`, copied back to `poc/e01/a05-websocket/Cargo.lock` | 1000:1000 in volume | Generated Phase 1; host copy remains in repo |
| Build artifacts | Volume `/workspace/target` | 1000:1000 | Deleted with volume (A04 measured 334M total workspace) |
| Tmp dirs | Volume `/workspace/tmp`, `/workspace/target` | 1000:1000 | Deleted with volume |
| Containers | Fetch + test, limits 2 vCPU / 4 GiB / swap 4 GiB / PID 128 | uid 1000 (chown helper is a separate `--rm` admin prep only) | Removed after each phase |
| Disk | Volume content measured with `du`; require ≥40 GiB free after cleanup | — | `docker volume rm` frees it |

The integration test (`tests/websocket.rs`) spawns the compiled binary on an
ephemeral loopback port, performs a real WebSocket handshake with
tokio-tungstenite, sends `AGENT_HQ_WS_PING`, asserts the identical echo,
closes the socket, and always terminates the server process afterward. All
startup/connection/exchange steps have bounded timeouts (10s / 10s / 5s close).
No mock client and no direct handler invocation are used.
