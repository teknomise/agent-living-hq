# AHQ-E04-B1-R2B — Executor Identity & Session Transaction Integrity (evidence)

Scope: F2 (Executor instance identity), F3 (attempt-bound state), F4 (atomic session/attempt),
F10 (referential integrity, registry revision). Baseline: R2A working tree on `cddcec1`.
Not R2C. Not committed. Design, transition matrix and transaction table: `backend/README.md`, R2B.

All runs use a fake OpenCode runtime and fixtures. The Executor, Control Plane and SurrealDB
4.0.2 are the real binaries. **No real OpenCode runtime or model was executed.**

## Results

| Check | Result |
|---|---|
| Baseline R2A source | backend 74/74 |
| Final source, full backend suite, 3 consecutive runs | 101/101 each |
| Integrity + registry, 8 copies at once (machine load 38) | 200/200 |
| cancel_safety + integrity + executor_identity ×3 / sessions r2a, r2b, e04 ×3 | 87/87, 39/39 |
| Mutations | 17/17 detected |
| `cargo fmt --check`, `cargo build --locked`, `git diff --check` | clean |
| `cargo clippy --all-targets` | exit 0; warnings only in code that predates R2B |
| Frontend `npm test` / `tsc --noEmit` / build | 96/96 / 0 / 0 |

`source-before.sha256` / `source-after.sha256` hash backend `src`, `tests`, Cargo files and the
frontend `src`, `tests`. SHA-256 of the two lists: `e0a66a38cb21a062c4e5f3d7898d8e7db7ff8b4b32fbec41a14e556aeae6fa04` → `a8291c79e22e2bac7a7bd1ff3f622bf8ae742adaf2cf3d7787ae0bc33694d167`.

## Tests

| ID | Test |
|---|---|
| T01, T03 | `executor_identity::r2b_t01_t03_…` (real Executor binary), `ledger::t03_…` |
| T01–T04 | `sessions::r2b_t01_t02_t03_t04_…` (Executor and Control Plane restarts) |
| T04 | `integrity::r2b_t04_…`, `r2b_successor_instance_…`, `r2b_attempt_without_instance_id_…` |
| T05 | `integrity::r2b_t05_…`, `r2b_unresolved_older_attempt_…` |
| T06, T07, T08 | `integrity::r2b_t06_t07_t08_…`, `session_state` unit tests |
| T09 | `integrity::r2b_t09_…` (2 tests) |
| T10 | `integrity::r2b_t10_…` |
| T11 | `integrity::r2b_t11_…` |
| T12 | `integrity::r2b_t12_…` |
| T13 | `integrity::r2b_t13_…` (fault injected in the session, claim and attempt table) |
| T14 | `integrity::r2b_t14_…` |
| T15 | `sessions::r2b_t15_…` (same Control Plane, and after its restart), `sessions_api::watcher_never_gives_up_…` |
| T16 | `integrity::r2b_t16_…`, `sessions::r2b_t16_…` |
| T17 | `integrity::r2b_t17_…`, `sessions::r2b_t17_…` |
| T18 | all R2A tests: `cancel_safety` (12), `ancestry` (2), `sessions::r2a_…` |
| migration v6 | `integrity::r2b_migration_v6_…` |

## Reproducers

`r1_*_on_r2a.rs` are the R1 scenarios (and T15) against the R2A source: 7 do not hold, 2 do
(`logs/prefix-r1-on-r2a.log`). `r1_http_executor_epoch_across_executor_restart` expects the
ledger epoch to change on restart; that stays intentionally unmet — the instance id replaces it.
`run.sh`, `suite.sh`, `lane.sh`, `fmt.sh`, `mut.py` are the container runner and the mutations.

## Found while verifying

- Under load, a concurrent registry write could give up with a database error: the driver returns
  the generic "not executed" text first and hides the conflict. All statement errors are now read
  and the SDK's `TransactionConflict` detail is used. Covered by the run under load.
- Mutations m13 (watcher gives up) and m15 (older attempt drives the session) first survived; each
  got a permanent test.
- Two test-harness races were fixed without changing assertions: the database port opens before it
  serves (503), and `e03_*` tests read a pid file the fake runtime writes just after `running`.
  The second is in `HEAD` too (`logs/full-suite-before-pid-wait.log`, 100/101).

## Known limits

- An attempt whose Executor was replaced can only become UNKNOWN / RECONCILED_RUNNING; it stays
  blocked until E04.02/E04.09, even if the old process did finish.
- The dispatch lock is in memory: one Control Plane per database.
- R2A limits (no verified cgroup boundary) are unchanged.
- `list_open_attempts` scans the attempt table, at Control Plane startup only. Per-session queries
  use existing indexes, so no index was added.
