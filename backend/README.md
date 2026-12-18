# Agent HQ Backend (E02 foundation)

Rust Control Plane + Executor promoted from the accepted POC07 crate
(`poc/e01/poc-07-streaming-recovery/`), extended with E02 foundation:

- SurrealDB-backed command intent + durable event journal (POC07),
  plus E02 tables: `user_account`, `auth_session`, `workspace`,
  `user_workspace_selection`, `agent_profile`, `schema_version`
  (versioned, idempotent migrations at CP startup).
- Human auth (H3): Argon2id password hashing, opaque session tokens
  (only SHA-256 hash stored), HttpOnly cookie, SameSite=Lax, CSRF
  header + Origin check on cookie-authenticated mutations, 24 h
  expiry, rotation on login, revocation on logout, login rate
  limiting (5 failures / 60 s per IP+principal → 429).
- Workspace registry (H2): one CP-configured root
  (`AHQ_WORKSPACE_ROOT`); registration takes a single relative
  directory name, canonicalizes server-side, and rejects traversal,
  symlink escapes, and outside-root paths. Browsers send workspace
  IDs only, never filesystem paths.
- Agent Profile/routing: read-only API over the provisioned profile
  row (`provenance` distinguishes initial provisioning).

No native execution is exposed by the E02 frontend. The Executor's
fixture/opencode spawn paths remain backend code from POC01/POC03/POC07
for regression and E03 reuse; they are not wired into the E02 UI.

## Environment (CP)

| Variable | Meaning |
|---|---|
| `POC01_HTTP_PORT` | CP HTTP port (default 18080) |
| `POC01_SOCKET_DIR` / `POC01_CP_IDENTITY_FILE` | Executor IPC socket dir / CP identity pin file |
| `AHQ_SURREAL_URL` (fallback `POC07_SURREAL_URL`) | e.g. `ws://127.0.0.1:18002` |
| `AHQ_SURREAL_NS` / `AHQ_SURREAL_DB` / `AHQ_SURREAL_USER` / `AHQ_SURREAL_PASS` | SurrealDB coordinates (dev values only) |
| `AHQ_TOKENS` (fallback `POC07_TOKENS`) | Static dev bearer tokens `principal:token[:expiry_ms]` (regression compat) |
| `AHQ_INITIAL_OWNER_PASSWORD` | **Required on first boot** when no user exists; hashed immediately, never stored/logged. CP refuses to start without it in that state (fail-closed, no default credential) |
| `AHQ_INITIAL_OWNER_PRINCIPAL` | Default `owner` |
| `AHQ_WORKSPACE_ROOT` | Canonicalized at startup; workspace endpoints 503 until set/valid |
| `AHQ_COOKIE_SECURE` | `1` adds the `Secure` cookie attribute |

## Local development (no Docker)

```bash
# 1) SurrealDB (staged binary, POC02.2-verified v4.0.2 asset):
surreal start --user root --pass <dev-pass> --bind 127.0.0.1:18002 surrealkv:///tmp/ahq-e02-data &
# 2) Backend:
AHQ_SURREAL_URL=ws://127.0.0.1:18002 AHQ_SURREAL_PASS=<dev-pass> \
AHQ_INITIAL_OWNER_PASSWORD=<operator-chosen> AHQ_WORKSPACE_ROOT=/tmp/ahq-workspaces \
cargo run --locked --bin agent-hq-server &
# 3) Executor (only needed for execution surfaces; not used by E02 UI):
POC01_SOCKET_DIR=/tmp/ahq-ipc POC01_LEDGER_PATH=/tmp/ahq-ledger.jsonl \
POC01_CP_IDENTITY_FILE=/tmp/ahq-cp.identity POC01_FIXTURE_BIN=/workspace/target/debug/poc-fixture \
cargo run --locked --bin agent-hq-executor &
# 4) Frontend (Vite proxies /api -> 127.0.0.1:18080):
npm run dev
```

## Administrator runtime verification (disposable container)

Mirror of the POC07 runbook pattern (image
`rust:1.100.1-bookworm@sha256:e8e9a265…`, label
`agent-hq.task=AHQ-E02.1`, named volume `agent-hq-e02-work`):

- **Phase 0:** git baseline, image inspect, disk ≥40 GiB free,
  container count, predecessor checksums (commands in repo history
  of POC07.2 runbook apply unchanged).
- **Phase 1:** volume + source tar (`backend/` + root frontend
  sources not needed for backend build) + SurrealDB asset download
  with sha256 `e68d53a5…380c77f8c` verification +
  `cargo generate-lockfile && cargo fetch --locked && cargo build --locked`;
  copy `Cargo.lock`/`build.log` back.
- **Phase 2:** offline test container (`--network none`, limits as
  POC07.2, tmpfs `/tmp`) running
  `cargo test --locked --offline -- --test-threads=1 --nocapture`
  (foundation + streaming suites), output copied back.
  Browser E2E: serve the built frontend (`npm run build` +
  `npm run preview` or `vite dev`) against the CP from the same
  disposable network namespace is **not** assumed; instead the
  walkthrough (login → workspace → reload → logout) is executed by
  the administrator/agent with the dev servers on loopback and
  recorded in the completion report.
- **Phase 3:** remove only POC-E02 container/volume, verify label
  filter empty, volume absent, no `agent-hq` process, disk ≥40 GiB,
  predecessor checksums unchanged. No `docker prune`.

Synthetic credentials (SurrealDB root pass for the disposable
instance, initial-owner password supplied via env by the operator)
exist only inside the disposable volume/container and vanish with it.
