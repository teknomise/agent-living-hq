# AHQ-E04-B1-R2A — Cancellation Safety & Active Claim Integrity (evidence)

Scope: F1 (CANCEL_UNVERIFIED must stay unresolved), F8 (terminal evidence validation), F9
(minimum mitigation for a false "clean" cancellation). Not R2B/R2C. Not committed.

## Layout

- `reproducers/` — the independent-review reproducers (R1) kept as-is: `review_registry.rs`,
  `review_http.rs`, `run.sh`. They target the pre-R2A API (`attempt_update` had 8 arguments) and are
  **not compiled in the project**; their scenarios live on as permanent tests (below).
  `run-scratch.sh` is the disposable-container runner used for R2A; `mutation-*.py` are the
  mutations. Scratch runs need a SurrealDB v4.0.2 binary (`AHQ_SURREAL_BIN` / `POC07_SURREAL_BIN`).
- `logs/prefix-*.log` — reproducers run against the unfixed working tree (**they fail**: this is the
  proof that the safety tests fail before the fix).
- `logs/postfix-*.log` — full backend suite and repeated concurrency runs after the fix.
- `logs/mutation-*.log` — each mutation makes the new tests fail.

## Permanent tests

| ID | Test |
|---|---|
| T01 | `cancel_safety::t01_cancel_unverified_keeps_the_claim_and_is_not_ended` |
| T02 | `sessions::r2a_surviving_descendant_…` (sequential follow-up → 409 `ATTEMPT_UNRESOLVED`, no attempt, no spawn) |
| T03 | `cancel_safety::t03_…` (8 concurrent × 6 rounds) + `sessions::r2a_surviving_descendant_…` (8 concurrent) |
| T04 | `sessions::r2a_surviving_descendant_…` (Control Plane SIGKILL) |
| T05 | `cancel_safety::t05_protection_survives_database_kill` |
| T06 | `sessions::r2a_surviving_descendant_…` (cancel ∥ 4 follow-ups) |
| T07 | `cancel_safety::t07_…` (also: claim row deleted ⇒ still refused) |
| T08 | `cancel_safety::t08_…` |
| T09 | `cancel_safety::t09_…` |
| T10 | `cancel_safety::t10_…` |
| T11 | `cancel_safety::t11_…` |
| T12 | `cancel_safety::t12_…` (5 legacy shapes, DB that already recorded v4) |
| T13 | `cancel_safety::t13_…` |
| T14 | `sessions::r2a_surviving_descendant_…` + `ancestry::*` |
| T15 | `cancel_safety::t15_…` + `sessions::r2a_provably_never_dispatched_…` |
| T16 | `sessions::r2a_normal_completion_with_valid_evidence_still_accepts_followup` |
| T17 | `cancel_safety::t17_…` + `sessions::r2a_unresolved_session_does_not_block_other_sessions` |

## Known limits (not claimed)

- `POC01_ALLOW_UNVERIFIED_CGROUP=1` environment, uid 1000, no cgroup: a clean report means
  "session + tracked parent chain empty", **not** "cgroup empty". A process reparented away before
  any scan, or a double fork whose parent is already gone, is not detectable here (E04.02/E04.05).
- A CLI-transport process that exits by itself is accepted as COMPLETED/FAILED on its reaped exit;
  its descendants are not scanned there (no cleanup report on that path).
- The UI does not offer a "repeat cancel" action for CANCEL_UNVERIFIED (API only).
