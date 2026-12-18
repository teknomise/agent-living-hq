# Agent HQ POC — Minimal Axum HTTP Server (AHQ-E01-A04)

Technical feasibility experiment only. Not an Agent HQ backend implementation.

- `GET /healthz` → `200 OK`, `application/json`, body
  `{"status":"ok","service":"agent-hq-poc"}`
- Binds `127.0.0.1`, port from `PORT` env (default 3000), graceful shutdown on Ctrl-C.
- Dependencies (exact pins, from crates.io): axum 0.8.9, tokio 1.54.2,
  serde 1.0.230, serde_json 1.0.157 (dev). MSRV max 1.85 < Rust 1.100.1.

No `Cargo.lock` exists yet. It is generated in A04.2 Phase 1 below and may be
copied back to this directory for reproducibility. Compilation and the HTTP
test have **not** been run yet (A04.1 prepared source only).

## Administrator execution procedure (A04.2)

Verified image from A03 (pull only if absent; Phase 1 is the only networked step):

```bash
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-A04.2"

# Phase 0 — preflight (stop if available disk < 40 GiB or volume name already exists):
df -h /var/lib/docker; free -h; docker context show
docker image inspect "$RUST_IMAGE" --format '{{.Id}} {{.Os}}/{{.Architecture}} {{.Size}}'
docker volume ls | grep agent-hq-e01-a04-work || echo "volume absent: ok"

# Phase 1 — dependency acquisition (network authorized for this phase only):
docker volume create agent-hq-e01-a04-work
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-a04-work,dst=/workspace \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'chown -R 1000:1000 /workspace'
FETCH_NAME="agent-hq-e01-a04-fetch-$(date +%s)"
FETCH_CID=$(docker create --name "$FETCH_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a04-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker cp poc/e01/a04-http/. "$FETCH_CID":/workspace/
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch'
docker exec "$FETCH_CID" du -sh /workspace/.cargo /workspace/Cargo.lock
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/a04-http/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"

# Phase 2 — offline compilation + actual TCP HTTP integration test (network none):
TEST_NAME="agent-hq-e01-a04-test-$(date +%s)"
TEST_CID=$(docker run -d --name "$TEST_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a04-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_NET_OFFLINE=true \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'cd /workspace && cargo test --locked --offline')
docker inspect "$TEST_CID" --format 'User={{.Config.User}} NetworkMode={{.HostConfig.NetworkMode}} Memory={{.HostConfig.Memory}} MemorySwap={{.HostConfig.MemorySwap}} NanoCpus={{.HostConfig.NanoCpus}} PidsLimit={{.HostConfig.PidsLimit}} ReadonlyRootfs={{.HostConfig.ReadonlyRootfs}} CapDrop={{.HostConfig.CapDrop}} SecurityOpt={{.HostConfig.SecurityOpt}}'
WAIT_OUT=$(timeout 900 docker wait "$TEST_CID"); echo "container_exit=$WAIT_OUT"
docker logs "$TEST_CID"
docker rm "$TEST_CID"

# Cleanup (experiments only):
docker volume rm agent-hq-e01-a04-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
df -h /var/lib/docker
```

## Resources and lifecycle

| Resource | Location | Ownership | Lifecycle |
|---|---|---|---|
| Source copy | Named volume `/workspace` (image of repo files via `docker cp`) | uid/gid 1000 after admin chown helper | Deleted with volume in cleanup |
| Cargo registry cache | Volume `/workspace/.cargo` | 1000:1000 | Created Phase 1 (network), reused offline Phase 2, deleted with volume |
| Cargo.lock | Volume `/workspace/Cargo.lock`; optional copy back to `poc/e01/a04-http/Cargo.lock` | 1000:1000 in volume | Generated Phase 1; host copy (if taken) remains in repo |
| Build artifacts | Volume `/workspace/target` | 1000:1000 | Deleted with volume |
| Containers | Fetch + test, limits 2 vCPU / 4 GiB / swap 4 GiB / PID 128 | uid 1000 (chown helper is a separate `--rm` admin prep only) | Removed after each phase |
| Disk | Volume content measured with `du` in Phase 1; require ≥40 GiB free after cleanup | — | `docker volume rm` frees it |

The integration test (`tests/healthz.rs`) spawns the compiled binary on an
ephemeral loopback port, sends a real HTTP request over TCP, asserts status,
content type, and JSON body, then terminates the server process. It uses no
mock HTTP server and does not call the handler directly.
