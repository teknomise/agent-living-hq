# AHQ-E01-POC07.1 — Administrator Runbook (Streaming & Recovery, SOURCE stage)

Runtime is executed by the administrator on `tmserver22`. The agent
never runs Docker/builds/tests. Paste each phase's full output back.

- SurrealDB server binary: POC02.2-verified release asset
  `surreal-v4.0.2.linux-amd64.tgz` sha256
  `e68d53a556a2ab6cfdba2a91caefc9914de9d4f851af969a234ecbd380c77f8c`
  (88,922,108 bytes). Rust SDK crate `surrealdb` pinned **=4.1.0**.
- No provider/model invocation in POC07 (synthetic fixtures only);
  Phase 2 runs fully offline (loopback inside one container).
- Resource profile unchanged from E01: 2 vCPU, 4 GiB + 4 GiB swap,
  pids 128, uid/gid 1000:1000, read-only rootfs, `--cap-drop ALL`,
  `no-new-privileges`, no host mounts/sockets/published ports.

## Phase 0 — Preflight

```bash
cd /usr/local/share/ai-projects/agent-living-hq
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-POC07.1"
hostname; docker context show; df -h /var/lib/docker | tail -n 1
docker image inspect "$RUST_IMAGE" --format 'Id={{.Id}} Os={{.Os}}/{{.Architecture}} Size={{.Size}}'
docker volume ls | grep agent-hq-e01-poc07-work || echo "volume absent: ok"
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker ps -a --format '{{.Names}}' | wc -l
git status --porcelain; git rev-parse HEAD
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock \
  poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock \
  poc/e01/a08-process-tree/Cargo.lock poc/e01/a09-ipc/Cargo.lock \
  poc/e01/poc-01-rust-core/Cargo.lock poc/e01/poc-02-surrealdb/runtime-poc/Cargo.lock \
  poc/e01/poc-03-opencode-core/Cargo.lock
```

## Phase 1 — Dependencies + SurrealDB binary + build (networked fetch only)

```bash
docker volume create --label "$LABEL" agent-hq-e01-poc07-work
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-poc07-work,dst=/workspace \
  --cap-drop ALL --cap-add CHOWN --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" \
  -c 'mkdir -p /workspace/tmp /workspace/target /workspace/poc07run/bin && chown -R 1000:1000 /workspace'
tar -C poc/e01/poc-07-streaming-recovery -cf - . | docker run -i --rm --pull=never --network none \
  --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc07-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'tar -xf - -C /workspace'
FETCH_CID=$(docker create --name "agent-hq-e01-poc07-fetch-$(date +%s)" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc07-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c '
  set -eu
  URL="https://github.com/surrealdb/surrealdb/releases/download/v4.0.2/surreal-v4.0.2.linux-amd64.tgz"
  mkdir -p /workspace/poc07run/bin/dl
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL -o /workspace/poc07run/bin/surreal.tgz "$URL"
  else
    wget -q -O /workspace/poc07run/bin/surreal.tgz "$URL"
  fi
  echo "e68d53a556a2ab6cfdba2a91caefc9914de9d4f851af969a234ecbd380c77f8c  /workspace/poc07run/bin/surreal.tgz" | sha256sum -c -
  tar -xzf /workspace/poc07run/bin/surreal.tgz -C /workspace/poc07run/bin/dl
  find /workspace/poc07run/bin/dl -maxdepth 3 -type f -name surreal -exec cp {} /workspace/poc07run/bin/surreal \;
  chmod +x /workspace/poc07run/bin/surreal
  /workspace/poc07run/bin/surreal version
'
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch --locked && cargo build --locked > build.log 2>&1'
BUILD_EC=$?
echo "BUILD_EXIT=$BUILD_EC"
grep "^error" build.log 2>/dev/null | head -n 20 || true
docker cp "$FETCH_CID":/workspace/build.log poc/e01/poc-07-streaming-recovery/build.log
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/poc-07-streaming-recovery/Cargo.lock
sha256sum poc/e01/poc-07-streaming-recovery/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"
```

If the build fails, paste `build.log` (copied into the repo) — one
directed remediation round. Do not start Phase 2 on a failed build.

## Phase 2 — Offline streaming/recovery suite (foreground, serial)

```bash
TEST_CID=$(docker create --name agent-hq-e01-poc07-test --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network none --user 1000:1000 --read-only --tmpfs /tmp:size=512m,mode=1777 \
  --mount type=volume,src=agent-hq-e01-poc07-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --env CARGO_NET_OFFLINE=true \
  --env POC07_SURREAL_BIN=/workspace/poc07run/bin/surreal \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/bash "$RUST_IMAGE" -c '
    set -o pipefail
    cd /workspace
    id; ls -l /var/run/docker.sock 2>/dev/null || echo "docker socket absent: ok"
    /workspace/poc07run/bin/surreal version
    cargo test --locked --offline --test streaming -- --test-threads=1 --nocapture 2>&1 | tee /workspace/poc07run/test-output.txt
    echo TEST_EXIT=${PIPESTATUS[0]}
  ')
docker start -a "$TEST_CID"
echo "phase2_container_exit=$?"
docker inspect "$TEST_CID" --format 'NanoCpus={{.HostConfig.NanoCpus}} Memory={{.HostConfig.Memory}} MemorySwap={{.HostConfig.MemorySwap}} User={{.Config.User}} Network={{.HostConfig.NetworkMode}} Readonly={{.HostConfig.ReadonlyRootfs}} CapDrop={{json .HostConfig.CapDrop}} SecurityOpt={{json .HostConfig.SecurityOpt}} RestartPolicy={{json .HostConfig.RestartPolicy}} Mounts={{json .Mounts}} Ports={{json .NetworkSettings.Ports}}'
docker inspect "$TEST_CID" --format 'PidsLimit={{.HostConfig.PidsLimit}}' 2>/dev/null || echo "PidsLimit field unavailable in this Docker version"
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc07-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c '
    du -sh /workspace/poc07run /workspace/target /workspace/.cargo 2>/dev/null || true
    ls -lh /workspace/poc07run/
  '
docker run --rm --pull=never --network none --user 1000:1000 \
  --mount type=volume,src=agent-hq-e01-poc07-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/cat "$RUST_IMAGE" /workspace/poc07run/test-output.txt \
  > poc/e01/poc-07-streaming-recovery/poc07-test-output.txt
grep -E "^(T[0-9]+ PASS|test result)" poc/e01/poc-07-streaming-recovery/poc07-test-output.txt || true
```

Expected: `T01 PASS` … `T16 PASS`, `test result: ok. 16 passed`,
`TEST_EXIT=0`. Paste the full output. On any FAIL, paste as-is before
any rerun (one directed remediation round maximum).

## Phase 3 — Cleanup

```bash
docker rm "$TEST_CID" 2>/dev/null || true
docker volume rm agent-hq-e01-poc07-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker volume ls | grep agent-hq-e01-poc07-work || echo "volume absent: ok"
pgrep -a agent-hq || echo "no agent-hq process on host: ok"
df -h /var/lib/docker | tail -n 1
docker ps -a --format '{{.Names}}' | wc -l
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock \
  poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock \
  poc/e01/a08-process-tree/Cargo.lock poc/e01/a09-ipc/Cargo.lock \
  poc/e01/poc-01-rust-core/Cargo.lock poc/e01/poc-02-surrealdb/runtime-poc/Cargo.lock \
  poc/e01/poc-03-opencode-core/Cargo.lock
git status --porcelain; git rev-parse HEAD
```

No `docker prune` in any phase. Synthetic credentials exist only as
constants inside the disposable volume/container and vanish with it.
