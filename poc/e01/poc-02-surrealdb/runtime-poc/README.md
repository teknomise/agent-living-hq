# AHQ-E01-POC02.2 — Administrator Runbook (SurrealDB Community Runtime)

All Docker operations are executed by the administrator in a root shell on
`tmserver22`. The agent never runs Docker. Paste the full output of each
phase back to the agent.

- Server: SurrealDB Community **v4.0.2**, asset
  `surreal-v4.0.2.linux-amd64.tgz`,
  sha256 `e68d53a556a2ab6cfdba2a91caefc9914de9d4f851af969a234ecbd380c77f8c`
  (88,922,108 bytes, GitHub release v4.0.2 asset digest).
- Rust SDK: crate `surrealdb` pinned **=4.1.0** in `Cargo.toml`
  (compatibility with server v4.0.2 is what DB01 proves — not assumed).
- Storage: SurrealKV (`surrealkv://`) on the disposable named volume.
- Synthetic data only. Server binds loopback only inside the disposable
  `--network none` container. No paid service, no Cloud/Enterprise.

## Phase 0 — Preflight (host, read-only)

```bash
cd /usr/local/share/ai-projects/agent-living-hq
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-POC02.2"
hostname; docker context show; df -h /var/lib/docker | tail -n 1
docker image inspect "$RUST_IMAGE" --format 'Id={{.Id}} Os={{.Os}}/{{.Architecture}} Size={{.Size}}'
command -v surreal || echo "surreal binary absent on host: ok"
docker volume ls | grep agent-hq-e01-poc02-work || echo "volume absent: ok"
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker ps -a --format '{{.Names}}' | wc -l
git status --porcelain; git rev-parse HEAD
```

## Phase 1 — Acquire server binary + build harness (networked, disposable)

Expected duration: several minutes (large SDK dependency build).

```bash
docker volume create --label "$LABEL" agent-hq-e01-poc02-work
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-poc02-work,dst=/workspace \
  --cap-drop ALL --cap-add CHOWN --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" \
  -c 'mkdir -p /workspace/tmp /workspace/target /workspace/poc02run/bin && chown -R 1000:1000 /workspace'
tar -C poc/e01/poc-02-surrealdb/runtime-poc -cf - . | docker run -i --rm --pull=never --network none \
  --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc02-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'tar -xf - -C /workspace'
FETCH_CID=$(docker create --name "agent-hq-e01-poc02-fetch-$(date +%s)" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc02-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c '
  set -eu
  URL="https://github.com/surrealdb/surrealdb/releases/download/v4.0.2/surreal-v4.0.2.linux-amd64.tgz"
  mkdir -p /workspace/poc02run/bin/dl
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL -o /workspace/poc02run/bin/surreal.tgz "$URL"
  else
    wget -q -O /workspace/poc02run/bin/surreal.tgz "$URL"
  fi
  echo "e68d53a556a2ab6cfdba2a91caefc9914de9d4f851af969a234ecbd380c77f8c  /workspace/poc02run/bin/surreal.tgz" | sha256sum -c -
  tar -tzf /workspace/poc02run/bin/surreal.tgz | head -n 20
  tar -xzf /workspace/poc02run/bin/surreal.tgz -C /workspace/poc02run/bin/dl
  find /workspace/poc02run/bin/dl -maxdepth 3 -type f -name surreal -exec cp {} /workspace/poc02run/bin/surreal \;
  chmod +x /workspace/poc02run/bin/surreal
  /workspace/poc02run/bin/surreal version
  ls -lh /workspace/poc02run/bin/
'
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch --locked && cargo build --locked && ls -lh target/debug/agent-hq-poc02-runtime && target/debug/agent-hq-poc02-runtime versions /workspace/poc02run/bin/surreal'
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/poc-02-surrealdb/runtime-poc/Cargo.lock
sha256sum poc/e01/poc-02-surrealdb/runtime-poc/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"
```

If compilation fails, paste the full compiler output to the agent; the
agent will correct the source and you re-run only the build step
(`docker exec` rebuild after copying corrected source in the same way as
the `tar` step above). Do not start Phase 2 on a failed build.

## Phase 2 — Offline runtime suite (foreground, exit code read directly)

```bash
docker run --rm --pull=never --name agent-hq-e01-poc02-test --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc02-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --env CARGO_NET_OFFLINE=true --cap-drop ALL \
  --security-opt no-new-privileges:true \
  --entrypoint /workspace/target/debug/agent-hq-poc02-runtime \
  "$RUST_IMAGE" run-all /workspace/poc02run --fresh
echo "harness_container_exit=$?"
```

Expected: `RESULT DB01..DB12` lines, `SUMMARY ALL_PASS`, exit 0. Paste the
complete output. If any gate FAILs, paste it as-is — do not rerun blindly;
the agent analyses before any fix iteration.

## Evidence copy (before cleanup)

```bash
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc02-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c '
    grep -E "^(RESULT|SUMMARY)" /workspace/poc02run/results.txt || true
    echo "--- sizes ---"
    du -sh /workspace/poc02run/data-main /workspace/poc02run/data-restore /workspace/poc02run/exports /workspace/poc02run/bin 2>/dev/null || true
    ls -lh /workspace/poc02run/exports/ /workspace/poc02run/logs/ 2>/dev/null || true
    sha256sum /workspace/poc02run/exports/*.surql 2>/dev/null || true
    /workspace/poc02run/bin/surreal version || true
  '
docker run --rm --pull=never --network none --user 1000:1000 \
  --mount type=volume,src=agent-hq-e01-poc02-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/cat "$RUST_IMAGE" /workspace/poc02run/results.txt \
  > poc/e01/poc-02-surrealdb/poc02-results.txt
wc -l poc/e01/poc-02-surrealdb/poc02-results.txt; head -n 5 poc/e01/poc-02-surrealdb/poc02-results.txt
```

## Cleanup

```bash
docker volume rm agent-hq-e01-poc02-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker volume ls | grep agent-hq-e01-poc02-work || echo "volume absent: ok"
pgrep -a surreal || echo "no surreal process on host: ok"
df -h /var/lib/docker | tail -n 1
docker ps -a --format '{{.Names}}' | wc -l
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock \
  poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock \
  poc/e01/a08-process-tree/Cargo.lock poc/e01/a09-ipc/Cargo.lock \
  poc/e01/poc-02-surrealdb/runtime-poc/Cargo.lock
```

No `docker prune` in any phase. Synthetic root/tenant passwords exist only
inside the disposable volume/container and vanish with cleanup.

## What each RESULT proves

- DB01 SDK↔server v4.0.2 compatibility (connect, health, version,
  parameterized query, dedicated transaction commit, reconnect).
- DB02 persistent connection behaviour across a server restart
  (same-client recovery observed and recorded either way; fresh
  connection + data correctness required for PASS).
- DB03 SCHEMAFULL strictness (wrong type / missing / empty-assert /
  unknown-field rejections).
- DB04 single exclusive claim + sequential duplicate rejection.
- DB05 two **separate worker processes**, barrier-synchronised after both
  BEGIN, racing CREATE+COMMIT on the same `(tenant,resource,slot)`:
  exactly one winner, loser rejected, loser retry rejected, final count 1.
- DB06/DB07 database-per-tenant with scoped DB users: A reads own data,
  cannot read B's secret, cross-tenant update/insert ineffective, B
  unchanged (root-verified).
- DB08 two connections read revision 5, both conditional-update: exactly
  one wins, final revision 6 (no silent lost update).
- DB09 `(principal,idempotency_key)` unique + payload hash: duplicate
  same-hash replay rejected without second effect; different hash also
  rejected; final count 1.
- DB10 commit → SIGTERM restart → verify; uncommitted insert → SIGKILL →
  restart → committed present/revision intact, uncommitted absent.
  Host power-loss is explicitly NOT RUN (cannot be done safely in the
  disposable container).
- DB11 CLI export (both tenants) → fresh restore instance → import →
  counts equal, WI1 state/revision equal, typed relation row present,
  uniqueness probe rejected, tenant isolation re-probed on restored data.
- DB12 version/licence provenance recorded (asset sha256, SDK pin,
  SurrealKV, server tag).
