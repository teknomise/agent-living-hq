# AHQ-E01-POC01.1 — Integrated Rust Core Runtime Verification Report

Labels: **PASS** = proven by administrator-run output in this mandate;
**NOT RUN** = not exercised; **BLOCKED** = environment prerequisite
unavailable. Evidence files in this directory: `poc01-test-output.txt`
(sha256 `9785375da7d59786e88fbf7446fccb5c3118bc2dfe6fadc4301afc4bf45a8d55`),
`poc01-phase2b-output.txt` (`34389f5b2268145536aeb72c3494ca0460f2e0a97a4c5176744ceaadb82d3841`),
`poc01-phase2b-attempt1.txt` (`2c064e513dff97dd5e86bf1d28ab1253044840ef24273e1e358fde11d29a440e`),
`build.log` (final build, 0 errors), `Cargo.lock` (`40936b573ea2c12ab66a544294de94a697f77f6792c1e232fa35765884ea6ccd`).

## 1. Executive verdict

**PASS for the POC01.1 integrated scope.** Two separate executables
(`agent-hq-server` Control Plane, `agent-hq-executor`) ran as separate
processes and completed the full HTTP → authenticated IPC → PTY →
session-owned process tree → WS/HTTP status loop (T01), survived a
forced Control Plane kill with reconciliation and no duplicate spawn
(T02), rejected an unauthorized IPC peer with zero spawns (T03),
cleaned a whole process tree on cancellation (T04), and produced
measured resource numbers (T05). A distinct-UID run (CP uid 1001,
Executor uid 1002) additionally proved kernel-level IPC permissions
and a cross-uid spawn (Phase 2b, §4). Option A/cgroup containment was
not used and is not claimed; Option B semantics held throughout.

## 2. Environment

- Host `tmserver22`, Docker context `default`; disposable containers
  `--network none` (Phase 2/2b), 2 vCPU / 4 GiB + 4 GiB swap / pids 128,
  uid 1000:1000 (Phase 2), read-only rootfs, `--cap-drop ALL`,
  `no-new-privileges:true` (Phase 2b adds only CHOWN/SETUID/SETGID/
  DAC_OVERRIDE/FOWNER for runuser-based identity switching).
- Toolchain image `rust:1.100.1-bookworm@sha256:e8e9a265…` (E01-verified).
- Builds offline with `cargo build/test --locked --offline` after a
  networked Phase 1 fetch; final build `BUILD_EXIT=0`.
- Repository HEAD `ba0cf015288a7d6ae7cd08c742693875d60c6cef` unchanged;
  all work inside untracked `poc/`.

## 3. Phase 2 — integration suite (T01–T05)

`cargo test --locked --offline --test integration -- --test-threads=1`:
**5 passed; 0 failed** in 2.79 s, `TEST_EXIT=0`, container exit 0.

| Test | Result | Evidence |
|---|---|---|
| T01 end-to-end | **PASS** | `execution=exec-1234-cp-1234-1 root_pid=1239`; echo observed over WebSocket; completed, direct reaped, `BYE` in output, fixture pid gone |
| T02 CP restart independence | **PASS** | `execution=exec-1252-cp-1252-1 root_pid=1257 executor_pid=1247`; CP SIGKILLed mid-hold; executor+session survived; new CP reconciled same root pid; `release` completed; spawn_count stayed 1 (no duplicate dispatch). This is identity re-authentication + query reconciliation, **not** native session resume |
| T03 unauthorized request | **PASS** | rogue UDS peer rejected at peer verification; `spawn_count=0` before and after; rogue session queryable: no (non-200) |
| T04 cancellation cleanup | **PASS** | `root_pid=1295 descendant_pid=1298 cleanup_ms=18`; report `VerifiedCleanWithinSession` (direct reaped, session empty, IO joined); both pids absent from /proc afterwards |
| T05 resource measurement | **PASS** | §5 numbers below |

Resource line (actual): `startup_executor_ms=101 startup_server_ms=103
baseline_rss_kb=8200 peak_fixture_rss_kb=1896 cpu_seconds_delta=0.020
peak_census_pids=2 workspace_bytes=1211 cleanup_ms=18`.
One synthetic task on a disposable container — no production capacity
claim is drawn from these numbers.

*Binary-version disclosure:* Phase 2 ran on the build current at that
time. Afterwards `spawn_pty` gained `builder.cwd("/")` plus per-stage
error tags (diagnosed in §4 attempt 2; fixtures are cwd-independent).
The final binary was rebuilt (`BUILD_EXIT=0`, `build.log` above) and
its changed spawn path was exercised end-to-end in Phase 2b (§4);
T01–T05 logic and assertions were not changed after their PASS.

## 4. Phase 2b — distinct-UID verification

Setup: IPC dir `drwx--x--- agent-hq-executor agent-hq-ipc`, socket
`srw-rw---- agent-hq-executor agent-hq-ipc`, CP pin file
`-rw-r--r-- agent-hq-cp agent-hq-ipc` containing `uid=1001`, pid and
starttime of the CP process (uid 1001); Executor uid 1002.

Attempt 1 (preserved in `poc01-phase2b-attempt1.txt`): spawn returned
502 — Executor rejected the peer with EACCES because the pin directory
mode `0700` (CP-owned) blocked the Executor's per-connection pin read.
Fail-closed behavior confirmed (spawn_count stayed 0). Runbook fixed
to `0711` (traverse-only for others).

Attempt 2: peer verification passed, spawn failed at
`stage=spawn_command … ENOENT`. Root cause from portable-pty source:
child cwd defaults to the passwd home; the service uid was created
without a home directory, so `current_dir()` pointed at a nonexistent
path. Fixed in `spawn_pty` with `builder.cwd("/")` (documented
adaptation in SOURCE-REPORT §3).

Attempt 3 (final, `poc01-phase2b-output.txt`): **PASS** —
`/healthz` 200 from CP (uid 1001); spawn via HTTP returned
**201 Created** `{"ok":true,"phase":"EXECUTING","pid":115,"sid":115,"pgid":115,"spawn_count":1,"session_id":"exec-99-cp-99-1",…}`;
Executor log: `spawned session=exec-99-cp-99-1 pid=115 sid=115 spawn_count=1`;
spawn-count file `1`. Cross-uid authenticated IPC + PTY spawn is
therefore verified at kernel-permission level, not just pin logic.

Scope honesty: Phase 2b exercised health + one spawn across uids.
Full lifecycle (cancel/restart) under distinct uids was **NOT RUN**
externally; the complete lifecycle is proven same-uid in T01–T05.
The A09 Phase 2b outstanding item is now superseded for the IPC/spawn
boundary by this run; it remains open only if a future gate requires
distinct-uid *lifecycle* evidence.

## 5. Acceptance matrix (mandate §8)

| Criterion | Status |
|---|---|
| Two executables as separate processes | **PASS** (all tests + Phase 2b) |
| HTTP/WebSocket integrated with IPC | **PASS** (T01 WS echo, HTTP CRUD) |
| IPC authentication/authorization preserved | **PASS** (T03 rogue rejected; Phase 2b pin uid=1001 verified by uid 1002) |
| Executor runs fixture through PTY | **PASS** (T01/T02/T04/T05, Phase 2b spawn) |
| Session survives CP restart | **PASS** (T02 SIGKILL CP, session continued) |
| Reconciliation without duplicate dispatch | **PASS** (T02 spawn_count stays 1) |
| Unauthorized request → no spawn | **PASS** (T03 spawn_count 0) |
| Cancellation cleans whole tree | **PASS** (T04 verified-clean report + /proc probes) |
| Resource usage measured | **PASS** (T05 numbers §3) |
| All integration tests pass | **PASS** (5/5) |
| Temporary resources cleaned | **PASS** (§6) |

## 6. Cleanup evidence

After the final run: volume `agent-hq-e01-poc01-work` removed
(`volume absent: ok`), no container labelled
`agent-hq.task=AHQ-E01-POC01.1`, no `agent-hq` process on the host,
disk 48G available, total container count unchanged at **47**.
A04–A09 lockfile checksums identical to baseline (verified in the
cleanup output and again from the repo). No `docker prune` used.
Harness Drop guards kill both children and remove test directories on
every path, including failures.

## 7. Limitations carried forward

- HTTP API is loopback-only without authentication (disposable POC
  boundary); production CP authN/Z is E02 work, not POC01 scope.
- Distinct-UID *lifecycle* (cancel/restart across uids) NOT RUN;
  distinct-UID spawn + permissions VERIFIED (§4).
- Single synthetic workload shapes; no load, no provider/OpenCode
  workload, no session resume semantics beyond CP-restart
  reconciliation (explicitly not equated in T02).
- Option A cgroup anchoring remains deferred to E02 (Option B used
  throughout, exactly as mandated).
- One-node, one-container-machine evidence only; no capacity claim.

## 8. Inventory

New/changed files confined to `poc/e01/poc-01-rust-core/`:
sources (`Cargo.toml` `5facc660…`, `src/bin/agent-hq-server.rs`
`15bd63fc…`, `src/bin/agent-hq-executor.rs` `90f04833…`,
`src/bin/poc-fixture.rs` `0f3a6b3d…`, `src/session.rs` `6b53a391…`
(final, incl. cwd/tag adaptations), `tests/integration.rs`
`173bd1cd…`, reused modules per SOURCE-REPORT §3), evidence
(`build.log`, `Cargo.lock` `40936b57…`, `poc01-test-output.txt`,
`poc01-phase2b-output.txt`, `poc01-phase2b-attempt1.txt`),
`README.md`, `AHQ-E01-POC01.1-SOURCE-REPORT.md`, this report.
Git: HEAD `ba0cf015…` unchanged, status only `?? poc/`, no commit/push.

**STOP.** POC-03 and POC-07 are not started (mandate §11).
