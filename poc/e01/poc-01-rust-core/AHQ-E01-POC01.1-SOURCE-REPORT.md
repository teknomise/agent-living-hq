# AHQ-E01-POC01.1 — Integrated Rust Core: Source Report

Status: **SOURCE READY** — implementation complete, runtime verification
pending administrator execution (README runbook Phases 1–2b). No runtime
claim is made in this document. Labels: **REUSED** (copied from a proven
A04–A09 source, see §3), **NEW** (written for POC01.1), **UNVERIFIED**
(expected to be settled by the runtime phases).

## 1. Inventory of existing evidence (read, not repeated)

| Capability | Proven POC | How POC01.1 uses it |
|---|---|---|
| HTTP server | A04 (`axum 0.8.9`, `/healthz` 200 over real TCP) | CP HTTP API patterns/deps |
| WebSocket | A05 (Axum WS echo; client via tokio-tungstenite 0.30) | CP `/ws` broadcast + test client |
| Child lifecycle | A06 (bounded collect/reap discipline) | superseded by A08 session stack, not re-copied |
| PTY + resize | A07 (portable-pty 0.9.0; bounded writer; `stty size` child-observed) | via A08 `spawn_pty`/`PtyIo`; resize inherited, not retested (§2) |
| Process tree | A08 (`OwnedSession`, SID census, pidfd verify-then-signal, `cancel_tree`) | Executor session management/cancel, verbatim modules |
| Authenticated IPC | A09 (UDS, length-prefixed JSON, SO_PEERCRED+uid+starttime pin, flock ledger, DISPATCH_ATTEMPTED, at-most-once, Option B) | Executor<->CP boundary, verbatim modules + adapted executor |

Dependency pins are taken exactly from the A04–A09 lockfiles
(axum =0.8.9, tokio =1.54.2, serde =1.0.230, serde_json =1.0.157,
portable-pty =0.9.0, libc =0.2.191; test-only tokio-tungstenite =0.30.0,
futures-util =0.3.34). `Cargo.lock` is generated and copied back during
administrator Phase 1, the same pattern as A03–A09/POC02.2; it does not
exist yet at source stage.

## 2. Integration design (minimum)

```
client ──HTTP/WS──> agent-hq-server (CP, Axum)
                      │  short-lived UDS connection per call:
                      │  SpawnRequest / QueryState / CancelRequest / InputRequest / Ping
                      ▼
                    agent-hq-executor ──spawn_pty──> poc-fixture (echo|hold|descendant|sleep)
                      │  OwnedSession: SID==root pid, pidfd-pinned,
                      │  census-by-SID observation, cancel_tree()
                      ▼
                    output/status ──> CP registry poller ──> WS events + HTTP query
```

- **Two executables, separate processes.** `agent-hq-server` (CP) and
  `agent-hq-executor` are independent binaries/processes with separate
  identities. The CP holds no execution state beyond an in-memory
  session→key registry for WS broadcasting; all authoritative state is
  the Executor's ledger + live sessions.
- **CP identity pin.** On startup the CP atomically writes its pin file
  (`principal=agent-hq-cp`, uid, pid, starttime from /proc, empty
  cgroup). The Executor re-reads the pin on **every** IPC connection
  and verifies SO_PEERCRED uid/pid, /proc starttime, and pins the peer
  with a pidfd (A09 `identity::verify_peer`, reused). A restarted CP
  rewrites the pin with its new pid/starttime — that is the trusted
  bootstrap making T02 reconciliation possible without any
  re-dispatch. Unverified-cgroup allowance is an explicit env opt-in
  (`POC01_ALLOW_UNVERIFIED_CGROUP=1`) for the disposable container,
  exactly as in A09 Phase 2b; the pin's cgroup field stays empty in
  POC01 (Option A deferred to E02, not claimed).
- **Spawn path (Option B).** Ledger `prepare` (fsynced PREPARED) →
  `mark_dispatch_attempted` (fsynced) → `OwnedSession::spawn_pty` →
  `record_executing` (pid/starttime/sid/pgid). Idempotency is the
  composite `(verified_principal, idempotency_key)` + payload hash:
  replay returns the recorded outcome without spawning; same key with
  a different payload is `IDEMPOTENCY_CONFLICT`. A monotonic
  spawn counter (response field + count file) makes "no duplicate
  spawn" directly assertable (T02/T03).
- **PTTY sessions.** Fixture runs under a PTY (24×80) as session root.
  Executor drains PTY output on every query/input/cancel and returns a
  bounded output tail. `InputRequest` writes to PTY stdin through the
  A08 bounded writer (5 s bound) — the one protocol extension beyond
  A09's message set, required for deterministic hold/release fixtures.
- **Cancel.** `cancel_tree` (A08, verbatim): SIGTERM per verified
  member via pidfd (identity re-verified per signal), SIGKILL fallback,
  bounded direct reap, SID census verification, IO finish/join —
  producing the `CancellationReport` (direct reaped / session empty /
  IO joined / escaped / zombies) surfaced through CP.
- **Query/reconciliation.** Live session → try_wait + census + output.
  No live entry → ledger-only Option B recovery: EXECUTING record
  whose pid/starttime/SID still verify → `RECONCILED_RUNNING`;
  otherwise fail-closed `UNKNOWN`. Recovery never respawns.
- **WS feed.** Per-connection poller over the CP's spawned registry:
  emits `{execution_id, phase, output_delta, output_tail,
  spawn_count, root_pid}` on change. After a CP restart the registry
  is empty and reconciliation is via HTTP `GET /executions/{id}`
  (documented boundary; T02 uses exactly that).

## 3. Reuse map (file-level provenance)

Copied **verbatim** (sha256 identical to origin at copy time):
`cancellation.rs`, `io.rs` (A08); `framing.rs`, `ledger.rs` (A09).

Copied with minimal, documented adaptations:
- A08 `session.rs` → `session.rs`: +2 public methods
  (`drain_pty`, `pty_write_bounded`) because A08 exposed PTY io only
  crate-internally and drained output only on finish/stop; plus
  `builder.cwd("/")` in `spawn_pty` and per-stage error tags (added
  after Phase 2b attempt 2): portable-pty otherwise defaults the
  child cwd to the passwd home, which for a service uid created
  without a home directory makes `spawn_command` fail ENOENT before
  exec (proven at runtime, §9 of the runtime report).
- A09 `identity.rs` → `identity.rs`: two import lines point at the
  renamed `a09_pidfd`/`a09_procfs` modules (name collision with the
  A08 pair in one crate).
- A09 `pidfd.rs` → `a09_pidfd.rs`: one import line renamed likewise.
- A09 `procfs.rs` → `a09_procfs.rs`: verbatim content under the new
  module name (no `/proc` cgroup logic in A08's procfs).

**NEW** (this mandate): `src/bin/agent-hq-executor.rs`,
`src/bin/agent-hq-server.rs`, `src/bin/poc-fixture.rs`,
`tests/integration.rs`, `Cargo.toml`, this report and the README.
Patterns reused (not code-copied) from A04/A05 (Axum routing/healthz/WS
upgrade), A09 executor (provision_socket 0710/0660 with post-bind
mode verification, Config-from-env, err/record response shapes,
validate_message discipline adapted to the new message set),
A09 cp_client (one-frame-per-connection call shape).
A06/A07 binaries and the A09 launcher/cgroup machinery are deliberately
**not** reused: A08's session stack supersedes A06, and Option B by
design has no launcher/anchor (deferred to E02 hardening).

## 4. Test matrix T01–T05

All tests spawn the real binaries as separate processes (same uid in
cargo tests; distinct-UID is the runbook Phase 2b). Run serially
`--test-threads=1`. Each test owns a temp dir, IPC dir, ledger, ports.

| ID | Scenario (mandate) | Harness implementation | Key assertions |
|---|---|---|---|
| T01 | End-to-end: HTTP→CP→IPC→Executor→PTY→WS, task completes, reaped | WS client connected first; POST echo fixture; HTTP input `hello-poc01`; await `ECHO:hello-poc01` over WS; input `exit`; poll query | spawn 201; WS echo observed; phase `COMPLETED`; `direct_reaped=true`; `output_tail` contains `BYE`; `spawn_count=1`; fixture pid gone from /proc |
| T02 | CP restart independence + reconciliation, no duplicate spawn | POST hold fixture; await `READY`; record root pid + spawn_count=1; **SIGKILL CP**; assert executor alive + fixture alive; start new CP (new pin, new port); GET same id; input `release` | same `root_pid` reconciled (`RUNNING`); spawn_count stays 1 before/after; output `RELEASED`; completes `COMPLETED` |
| T03 | Unauthorized request → no spawn | Rogue direct UDS client (test process, not pinned CP) sends well-formed SpawnRequest; executor must drop at peer verification | no `ok:true` response; spawn_count file stays `0`; rogue session not queryable (non-200); no process created |
| T04 | Cancellation cleans whole tree | POST descendant fixture; parse `DESCENDANT_PID`; POST cancel (grace 2 s) | report `VerifiedCleanWithinSession`, direct reaped, session empty, IO joined; root **and** descendant pids absent from /proc; subsequent query phase `CANCELLED` |
| T05 | Resource measurement | descendant fixture held; `/proc` sampling (methodology §5) | prints `RESOURCE_T05 …`; startup >0 and <30 s; baseline/peak RSS >0; census peak ≥2 (root+descendant); workspace bytes >0; cleanup <30 s; no capacity claims |

Failure handling in tests: every wait is bounded (15–30 s) with the
last observed state in the panic message; children are SIGKILLed on
drop and the temp dir removed, so a failed run leaves no processes.

## 5. Resource measurement methodology

Measured by the harness from `/proc` only (no external profilers):
startup = spawn→ready-file (Executor) / spawn→first HTTP 200 (CP);
baseline RSS = `VmRSS` CP+Executor before the task; peak RSS = sampled
fixture-root `VmRSS` during a 1 s hold; CPU = `utime+stime` tick delta
(USER_HZ=100); peak PIDs = Executor census-by-SID length; workspace
bytes = recursive size walk of the test directory; cleanup = cancel
POST → terminal response. Actual numbers are produced at runtime and
reported by the administrator phase; a single synthetic task supports
**no production capacity claim**.

## 6. Integrity checksums (A04–A09 unchanged)

Lockfiles (recomputed at source completion, identical to all prior
baselines): A04 `215793c8…729b6`, A05 `7cf31e6a…c7f`,
A06 `61b6baa5…d662a`, A07 `e0ee16f7…d68`, A08 `f6010f08…d81`,
A09 `1bd0cf71…9d5`. Reused source originals are listed in §3 with their
sha256 values in the session record (cancellation `a016ae6b…`,
io `d7ee041c…`, session `d32434b4…`, framing `51751ec5…`,
ledger `6d5aa206…`, identity `15b942db…`, a09 pidfd `d5aa3ced…`,
a09 procfs `198be11b…`, A09 executor `8efcfdd0…`).
No file under the A04–A09 directories was modified.

## 7. Risks, boundaries, and runtime expectations

- **Compile risk (moderate).** New executor/CP/test code is written
  against the copied, previously-compiled modules and pinned SDK
  versions, but it has not been compiled yet (agent has no Rust
  toolchain; build is administrator Phase 1). Expect at most small
  API-shape fixes in the one directed remediation round (§9 of the
  mandate); `build.log` is copied back automatically by the runbook.
- **Distinct-UID (§5 of mandate).** Cargo tests run CP and Executor
  under one uid: pid/starttime pinning and peer rejection are proven
  there, but kernel uid/gid enforcement is **not** — that is runbook
  Phase 2b (CP uid 1001 / Executor uid 1002, group socket perms). If
  Phase 2b cannot execute, it must be recorded **BLOCKED**, and the
  A09 Phase 2b outstanding item stays open. No mock substitution.
- **PTY output draining.** Query/Input refresh the output buffer via
  the added `drain_pty`; a fixture holding the slave open via a
  descendant can delay IO EOF — cancellation handles this through
  `cancel_tree`'s bounded finish (A08 semantics, honestly reported).
- **Scope guards.** HTTP is loopback-only without auth (disposable
  POC boundary, documented); fixture modes are an allowlist in both
  CP and Executor; no executor-side shell, no arbitrary argv from
  clients. Option A/cgroup containment is neither used nor claimed.

## 8. Git status and file inventory

- New files only under `poc/e01/poc-01-rust-core/`:
  `Cargo.toml`, `README.md`, `AHQ-E01-POC01.1-SOURCE-REPORT.md`,
  `src/lib.rs`, copied modules (`session.rs`, `cancellation.rs`,
  `io.rs`, `pidfd.rs`, `procfs.rs`, `framing.rs`, `ledger.rs`,
  `identity.rs`, `a09_pidfd.rs`, `a09_procfs.rs`),
  `src/bin/agent-hq-server.rs`, `src/bin/agent-hq-executor.rs`,
  `src/bin/poc-fixture.rs`, `tests/integration.rs`.
  (`Cargo.lock`, `build.log`, `poc01-test-output.txt` are generated
  during administrator phases.)
- Repository: branch `main`, HEAD
  `ba0cf015288a7d6ae7cd08c742693875d60c6cef` (unchanged); status shows
  only `?? poc/`. No commit, push, branch, install, or deployment.

## 9. Handoff

**SOURCE READY.** Stop here per mandate §11: administrator executes
README Phase 1 (lock + build), Phase 2 (offline T01–T05), Phase 2b
(distinct-UID), then cleanup. The agent writes the runtime verdict
report only from that actual output. POC-03 and POC-07 are not started.
