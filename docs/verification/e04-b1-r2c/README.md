# AHQ-E04-B1-R2C — Idempotency, Migration Hardening & Code Quality (evidence)

Scope: F5 (transaction conflicts), F6 (request idempotency), F7 (legacy data), F11 (code quality).
Baseline: the accepted R2B working tree on `cddcec1`. Not committed. The unified review package for
all of E04.01 is `E04.01-REVIEW.md` in this folder. Design tables: `backend/README.md`, R2C.

All runs use a fake OpenCode runtime. Executor, Control Plane and SurrealDB 4.0.2 are the real
binaries, in containers without network. **No real OpenCode runtime or model was executed.**

## Results

| Check (final source) | Result |
|---|---|
| Full backend suite, 3 consecutive runs | 131/131 each |
| hardening + integrity + cancel_safety, 3 copies at once | 132/132 |
| sessions `r2a_` `r2b_` `r2c_` `e04_`, 4 copies at once | 76/76 |
| R1 review scenarios | 7/7 (R2B source: 4/7) |
| R2C mutations / R2B mutations on R2C source | 24/24 and 17/17 detected |
| `cargo fmt --check`, `cargo build --locked`, `git diff --check` | clean |
| `cargo clippy --all-targets` | exit 0; only historical warnings |
| `npm test` / `tsc --noEmit` / `npm run build` | 96/96 / 0 / 0 (frontend unchanged since R2B) |

## Tests

| ID | Registry (`tests/hardening.rs`) | HTTP (`tests/sessions.rs`) |
|---|---|---|
| T01–T05 | `r2c_t01_t05_…` | `r2c_t01_t05_t08_…` |
| T06 | `r2c_t06_…` | `r2c_t06_…` |
| T07 (8 at once) | `r2c_t07_…` | `r2c_t07_…` |
| T08 | — | `r2c_t01_t05_t08_…` (Control Plane restart) |
| T09 | `r2c_t09_a_lost_race_…`, `r2c_t09_foreign_write_…` | `r2c_t09_t11_…` |
| T10 | `r2c_t10_…` (database process frozen) | `r2c_t10_…` |
| T11 | — | `r2c_t09_t11_…` (spawns counted) |
| T12, T13, T14, T16 | `r2c_t12_t16_…` from E03, v4, v5 and v6+v7 | T13: `r2c_t13_t15_…` |
| T15 | `r2c_t15_…` | `r2c_t13_t15_…` |
| T17 (14 cut points) | `r2c_t17_…` | — |
| T18 | all R2A/R2B tests and the 17 R2B mutations | same |

Also: `r2c_older_registrations_…` (rows before v7), `r2c_constraint_…`, `r2c_one_bad_row_…`, and unit
tests in `db.rs`, `request_identity.rs` and `session_store.rs`.

## Reproducers

`r1_*.rs` are the independent-review scenarios. On the R2B source 3 of 7 do not hold
(`logs/prefix-r1-on-r2b.log`): a replay from another workspace got 200, the registry accepted
another payload, and one unknown status stopped the start. On R2C 7 of 7 hold
(`logs/postfix-r1-on-r2c.log`). Two expectations were adapted on purpose: two open attempts must be
flagged and blocked (not settled), and CANCEL_UNVERIFIED must refuse, whatever the refusal is called.

`probe.rs` recorded the driver's real error shapes. It also showed that a query on a frozen
database never returns, which is why every query has a deadline.
`mut.py` / `mut_r2b.py` are the mutations, `suite.sh`, `run.sh`, `fmt.sh` the container runner.

## Found while verifying

- An interruption between two v5 steps made the next start record an extra `claim_restored`. Fixed;
  covered by T17.
- The first collision tests did not really collide. A deterministic test now holds a transaction
  open and proves a second round.
- An `UNKNOWN` attempt was dispatched again on a replay of its request. It is now only watched.
- **A gap left by R2A (F9).** One full run ended with a clean "cancelled" while a descendant might
  have escaped (`logs/full-suite-before-late-escape-fix.log`). The scan remembered only processes
  that had already left the session; one that left during the cancellation was forgotten. A
  deterministic test proves it on the old code (`logs/prefix-late-escape.log`). Every process seen in
  the tree is now remembered. The HTTP fixture also waits until `setsid` has happened, because a
  cancellation before that may truthfully be clean.
- Mutations n07 (digest not stored), n12 (no deadline) and n24 (claim alone does not block) were first
  not caught by a test failure. One test was added and two were tightened. n24 was still stopped by
  the unique index, but as a database error instead of a refusal.
- A database that could not be asked was read as "no user", "no session" or "no attempts" in the login,
  the login check, the session list and the permission reply. All of them now report the fault.

The mutations ran just before the F9 fix above, which touches only `session.rs`, `cancellation.rs` and two
test files. m13 needs the `--bins` target.
