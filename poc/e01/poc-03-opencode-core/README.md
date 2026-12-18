# AHQ-E01-POC03 — Administrator Runbook (OpenCode Native Runtime)

Runtime is executed by the administrator on `tmserver22`. The agent
never runs Docker and never runs a model invocation. Secrets are never
printed: the auth export file is created by redirection, copied inside
the disposable volume, imported there, and deleted (details below).

Entry gate: `AHQ-E01-POC03-ENTRY-GATE.md` (PASS with disclosed bounds).
Provider/model: the administrator pins **one** OpenRouter model that
already exists on this host. Verify candidates (names only, no secrets):

```bash
opencode --version
opencode models 2>/dev/null | grep '^openrouter/' | head -n 30
# Pilih SATU model dari daftar itu, misal openrouter/<model-id>.
# Isi variabel POC03_MODEL di bawah dengan nilai persis itu.
```

## Phase 1 — Build + stage binary/config/auth (administrator only)

```bash
cd /usr/local/share/ai-projects/agent-living-hq
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-POC03"
# >>> GANTI dengan model OpenRouter yang Anda pilih dari daftar di atas:
POC03_MODEL="openrouter/REPLACE_WITH_CHOSEN_MODEL"

docker kill agent-hq-e01-poc03-test 2>/dev/null || true
docker rm -f agent-hq-e01-poc03-test 2>/dev/null || true
docker volume rm agent-hq-e01-poc03-work 2>/dev/null || true
docker volume create --label "$LABEL" agent-hq-e01-poc03-work
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-poc03-work,dst=/workspace \
  --cap-drop ALL --cap-add CHOWN --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" \
  -c 'mkdir -p /workspace/tmp /workspace/target /workspace/poc03run/bin /workspace/poc03run/home/.config/opencode && chown -R 1000:1000 /workspace'
tar -C poc/e01/poc-03-opencode-core -cf - . | docker run -i --rm --pull=never --network none \
  --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc03-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'tar -xf - -C /workspace'

# Stage binary + config + auth export (file-to-file mounts; contents never displayed):
umask 077; opencode auth export > /tmp/poc03-auth-export.json; ls -l /tmp/poc03-auth-export.json
docker run --rm --pull=never --network none --user 0:0 --cap-add DAC_OVERRIDE \
  -v /root/.opencode/bin/opencode:/src/opencode:ro \
  -v /root/.config/opencode/opencode.jsonc:/src/opencode.jsonc:ro \
  -v /tmp/poc03-auth-export.json:/src/auth-export.json:ro \
  --mount type=volume,src=agent-hq-e01-poc03-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c '
    cp /src/opencode /workspace/poc03run/bin/opencode
    cp /src/opencode.jsonc /workspace/poc03run/home/.config/opencode/opencode.jsonc
    cp /src/auth-export.json /workspace/poc03run/auth-export.json
    chmod 0755 /workspace/poc03run/bin/opencode
    chown 1000:1000 /workspace/poc03run/auth-export.json
    chmod 0600 /workspace/poc03run/auth-export.json
    ls -l /workspace/poc03run/bin/opencode /workspace/poc03run/home/.config/opencode/opencode.jsonc /workspace/poc03run/auth-export.json
  '
rm -f /tmp/poc03-auth-export.json; echo "host auth temp deleted"

FETCH_CID=$(docker create --name "agent-hq-e01-poc03-fetch-$(date +%s)" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-poc03-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c '
  /workspace/poc03run/bin/opencode --version
  HOME=/workspace/poc03run/home /workspace/poc03run/bin/opencode auth import /workspace/poc03run/auth-export.json
  rm -f /workspace/poc03run/auth-export.json
  ls -la /workspace/poc03run/home/.local/share/opencode/ 2>/dev/null || true
'
IMPORT_EC=$?
echo "AUTH_IMPORT_EXIT=$IMPORT_EC"
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch --locked && cargo build --locked > build.log 2>&1'
BUILD_EC=$?
echo "BUILD_EXIT=$BUILD_EC"
docker cp "$FETCH_CID":/workspace/build.log poc/e01/poc-03-opencode-core/build.log
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/poc-03-opencode-core/Cargo.lock
sha256sum poc/e01/poc-03-opencode-core/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"
```

Do **not** run `opencode auth list` or `cat` any credential file, and do
not paste auth contents anywhere. If `auth import` fails, paste only
its error *message* (no file contents) to the agent.

## Phase 2 — Native runtime test (single-purpose container, provider egress only)

This container deliberately does **not** use `--network none`: the
OpenCode child must reach the authorized OpenRouter route. It has no
published ports, binds only loopback internally, mounts no host paths,
and its only writable area is the disposable volume. This is the
disclosed entry-gate bound (§5 items 6–8 of the entry-gate doc).

```bash
if [ "$IMPORT_EC" -ne 0 ]; then
  echo "STOP: auth import gagal (exit=$IMPORT_EC) — Phase 2 tidak dijalankan."
elif [ "$POC03_MODEL" = "openrouter/REPLACE_WITH_CHOSEN_MODEL" ]; then
  echo "STOP: POC03_MODEL masih placeholder — isi model OpenRouter yang Anda pilih dulu."
else
docker run --rm --pull=never --name agent-hq-e01-poc03-test --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only --tmpfs /tmp:size=512m,mode=1777 \
  --mount type=volume,src=agent-hq-e01-poc03-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --env CARGO_NET_OFFLINE=true \
  --env POC03_MODEL="$POC03_MODEL" \
  --env POC03_OPENCODE_BIN=/workspace/poc03run/bin/opencode \
  --env POC03_OPENCODE_HOME=/workspace/poc03run/home \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/bash "$RUST_IMAGE" -c '
    set -o pipefail
    cd /workspace
    id; ls -l /var/run/docker.sock 2>/dev/null || echo "docker socket absent: ok"
    cargo test --locked --offline --test opencode_native -- --test-threads=1 --nocapture 2>&1 | tee /workspace/poc03run/test-output.txt
    echo TEST_EXIT=${PIPESTATUS[0]}
  '
echo "phase2_container_exit=$?"
docker run --rm --pull=never --network none --user 1000:1000 \
  --mount type=volume,src=agent-hq-e01-poc03-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/cat "$RUST_IMAGE" /workspace/poc03run/test-output.txt \
  > poc/e01/poc-03-opencode-core/poc03-test-output.txt
grep -E "POC03_EVIDENCE|POC03 PASS|test result" poc/e01/poc-03-opencode-core/poc03-test-output.txt || true
fi
```

Expected duration: minutes (three bounded model interactions: success
task, interrupt task, resume task). No retries are built in — a FAIL is
evidence, paste it as-is.

## Cleanup (deletes imported credentials + native session store with the volume)

```bash
docker volume rm agent-hq-e01-poc03-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker volume ls | grep agent-hq-e01-poc03-work || echo "volume absent: ok"
# NOTE: do not pgrep for opencode on the host — the host's own OpenCode
# service (this agent harness) legitimately matches; POC cleanup is
# proven by volume absence + no labelled containers above.
pgrep -a agent-hq || echo "no agent-hq process on host: ok"
df -h /var/lib/docker | tail -n 1
docker ps -a --format '{{.Names}}' | wc -l
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock \
  poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock \
  poc/e01/a08-process-tree/Cargo.lock poc/e01/a09-ipc/Cargo.lock \
  poc/e01/poc-01-rust-core/Cargo.lock poc/e01/poc-01-rust-core/AHQ-E01-POC01.1-RUNTIME-VERIFICATION.md \
  poc/e01/poc-03-opencode-core/Cargo.lock
git status --porcelain; git rev-parse HEAD
```

No `docker prune` in any phase. If anything fails, paste the relevant
log segment (never credential contents) and stop — one directed
remediation round maximum, per mandate §9.
