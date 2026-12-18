# AHQ-E01-POC03-CLOSEOUT — Evidence Reconciliation & PM Acceptance Preparation

Documentation-only addendum. The original POC03 runtime report
(`AHQ-E01-POC03-OPENCode-RUNTIME-VERIFICATION.md`) is **not** modified
by this document; where this addendum qualifies a claim, it narrows the
*interpretation* of the evidence, never the recorded runtime facts.
No runtime, build, Docker, model invocation, or credential access was
performed for this closeout.

## §1 Executive Verdict

**POC-03: TECHNICAL PASS, with identified residuals.** The runtime
evidence proves native OpenCode execution through the Agent HQ Rust
Executor with captured native identity, verified task output,
interrupt with verified-clean process-tree cleanup, and resume of the
same native session. The residuals below concern *evidence strength
and security scope* (model-ID capture, billing attestation basis,
kernel-level workspace/network confinement, distinct-UID lifecycle,
resource-authorization paperwork) — none of them reopens the
fundamental technical result, and none should be read as making the
technical PASS retroactively invalid. Production security
requirements are **not** thereby satisfied.

## §2 Scope and Source Inventory

Examined read-only on 2026-12-15 (SHA-256 recomputed this session):

| Artifact | SHA-256 (prefix) | Role |
|---|---|---|
| `AHQ-E01-POC03-ENTRY-GATE.md` | `fc5108b2…` | Isolation entry gate (PASS with disclosed bounds) |
| `AHQ-E01-POC03-OPENCode-RUNTIME-VERIFICATION.md` | `c22f3a80…` | Original final report (baseline, unchanged) |
| `poc03-test-output.txt` | `098a443a…` | Final native test output (1 passed, 59.26 s) |
| `build.log` | `441d33d2…` | Final build log (0 errors) |
| `Cargo.lock` | `d7aa2cf0…` | POC03 lockfile from Phase 1 |
| `Cargo.toml` | `4bd02373…` | Crate manifest |
| `README.md` | `d63a1ead…` | Administrator runbook (flags in §5 below) |
| `src/bin/agent-hq-executor.rs` | `8daead2d…` | Adapter: model-optional spawn (§3) |
| `src/bin/agent-hq-server.rs` | `83901bda…` | CP forwarding/validation |
| `tests/opencode_native.rs` | `62383818…` | Native scenario test |
| POC01.1 runtime report | `bec5e670…` | Accepted predecessor evidence |
| POC02.2 runtime report | `8aa1d639…` | Accepted DB decisions |
| A09.2.4 runtime report | `34e6d897…` | Option B / Phase 2b predecessor |

Git: branch `main`, HEAD `ba0cf015288a7d6ae7cd08c742693875d60c6cef`,
status only `?? poc/` — unchanged by this closeout.

## §3 Model and Provider Evidence

| Claim | Classification | Basis |
|---|---|---|
| No explicit model override on the final run (`POC03_MODEL` empty; no `--model` argument passed) | **RUNTIME + SOURCE** | Test log line 45 `model=<opencode-builtin-default>`; Executor adds `--model` only `if let Some(m) = &model` (executor source); test treats empty env as builtin default |
| Built-in default was selected by the runtime | **RUNTIME** | The same log line plus successful completions with no model flag present |
| The built-in default is a free route | **ADMIN ATTESTATION** | Administrator instruction 2026-12-15 ("model free bawaan opencode"); no independent billing meter was read |
| Actual model ID used | **NOT VERIFIED** | Native event stream was consumed by the Executor to extract `sessionID`; the model ID inside those events was not extracted into retained evidence lines. No model call was made to discover it (mandate §4.1) |
| No purchase or new activation | **ADMIN ATTESTATION** | Administrator attestation at entry (existing authorized route; nothing bought/activated) |
| No paid-provider usage occurred | **NOT CLAIMED as independently verified** | Follows from the two attestation rows above plus the absence of any `--model`/paid-route configuration in the final run; no billing system was inspected |

Additionally recorded for completeness: an earlier attempt using a
Sonnet model **hung in provider-auth retry because no API key exists
for that model on this host** (identified by the administrator, killed
by the administrator). It produced no completion evidence and no
successful invocation claim rests on it. The final runtime report §3
already records this; this addendum preserves the classification
(admin-identified provisioning error, corrected by instruction).

## §4 Isolation and Security Boundaries

Runtime-proven/disclosed boundaries, reconciled against the entry
gate and runbook:

- **Container:** disposable labelled container, uid/gid 1000:1000,
  `--cap-drop ALL`, `no-new-privileges`, read-only rootfs + 512 MiB
  `/tmp` tmpfs, no Docker socket (runtime probe printed
  `docker socket absent: ok`), no published ports, no host-home
  mounts; only staged files (binary, `opencode.jsonc`, auth export)
  entered via administrator file-to-file copies during setup, and
  the auth staging file was deleted in-volume after import.
- **Workspace confinement (precise):** restriction is by **cwd + task
  scope under the shared Executor UID inside one container**. This is
  **not** evidence of kernel-enforced per-workspace filesystem
  isolation. The kernel boundary that *is* proven is the container
  boundary itself (read-only rootfs; only the disposable volume
  writable; no path to host files).
- **Network confinement (precise):** egress exists only because the
  single-purpose container has bridge NAT for the provider route.
  Restriction is **by construction** (one workload, one imported
  credential set, no other tools/credentials, no published ports).
  There is **no evidence of per-domain/per-provider firewall
  enforcement**.
- **IPC:** A09 Option B in effect (pin per connection, ledger,
  at-most-once). **Option A is not claimed.**
- **CP HTTP:** unauthenticated loopback inside the disposable
  boundary — a POC boundary, not a production exposure design.

Nothing in this section upgrades the entry gate: production isolation
requirements remain future work (§8).

## §5 Resource Profile and Authorization

These are two different facts and are kept separate:

**Profile actually used (RUNTIME/SOURCE):** 2 vCPU, 4 GiB memory +
4 GiB swap, PID limit 128 — as flagged in the runbook container
definitions (`README.md` Phase 1/2 `--cpus=2 --memory=4g
--memory-swap=4g --pids-limit=128`) and consistent with every prior
E01 runtime report (e.g. POC01.1 §2, POC02.2 §1 use the identical
profile). The suite completed inside this envelope.

**Authorization (DOCUMENTED BY REFERENCE):** the POC03 mandate §7
authorizes execution under *"the previously approved E01 environment
budgets"* and forbids increasing limits without authorization. No
standalone document in this repository states the numeric profile as
a separate approval artifact (the blueprint's candidate sizing is a
different, larger profile and is not the E01 disposable budget).
Classification: **authorization by incorporation-by-reference —
NOT EVIDENCED as a standalone numeric approval document.** This gap
in paperwork is recorded as-is; per mandate §4.3 it is **not** treated
as proof that the usage was unauthorized, and no re-experiment is
proposed to compensate for it. Carry-forward: E02 should record the
numeric budget explicitly in its mandate/runbook (§8 item 5).

## §6 Interrupt and Resume Evidence

Preserved exactly as recorded (test-output lines 50–54):

- Native session confirmed `RUNNING` with captured native id before
  cancellation was issued through the CP.
- Executor cancellation report: `direct_reaped=true`,
  `session_empty=true`, `io_workers_joined=true`,
  status `VerifiedCleanWithinSession`.
- The post-sleep output file (`should_not_exist.txt`) was absent
  (asserted in-test).
- Post-interrupt `session export` exited 0 (4142 B), contains the
  native session id and cancel/interrupt markers.
- Resume: new Agent HQ spawn carrying the **same** native session id
  completed the follow-up task; in-test equality assertion on the
  native id passed; `resumed.txt` verified by content + SHA-256.
- **Observation bound (unchanged):** `saw_sleep_in_output=false` —
  the literal command text was not observed in the captured output
  during the observation window. The lifecycle result (running →
  verified-clean cancel → same-session resume) stands on the report,
  export, and file evidence above; no claim is made that command text
  was independently observed.

## §7 Acceptance Matrix (AC01–AC18 reconciled)

Original verdicts are preserved from the runtime report. Added
columns classify the evidence and state the recommended PM
disposition. No technically-valid PASS is downgraded.

| AC | Original | Evidence classification | Qualification | PM disposition |
|---|---|---|---|---|
| AC01 version identified | PASS | RUNTIME (session-recorded `opencode --version` v2.5.1, host + staged binary) | — | Accept |
| AC02 provider/billing route | PASS | ADMIN ATTESTATION for free-default + RUNTIME/SOURCE for no-override | Model ID **NOT VERIFIED** independently (§3) | Accept as qualified |
| AC03 isolation entry gate | PASS | ENTRY-GATE REVIEW + runtime probes | Bounds in §4 apply | Accept as qualified |
| AC04 OpenCode via Executor | PASS | RUNTIME (spawn_count, evidence lines) | — | Accept |
| AC05 native session ID | PASS | RUNTIME (`ses_d8892af1…`, `ses_d889285d…`) | — | Accept |
| AC06 correlation HQ↔native | PASS | RUNTIME (spawn/query responses + ledger) | — | Accept |
| AC07 bounded task executed | PASS | RUNTIME (file + assertions) | — | Accept |
| AC08 events/provenance | PASS | RUNTIME (event stream parse + independent export) | Exports consumed in-disposable only | Accept |
| AC09 output content+SHA-256 | PASS | RUNTIME (`b5a77bb8…`, `d2eeb123…`) | — | Accept |
| AC10 completion from native evidence | PASS | RUNTIME (exit + native final events; phase gated on reap) | — | Accept |
| AC11 interrupt verified | PASS | RUNTIME (VerifiedClean report + export markers) | `saw_sleep_in_output=false` (§6) | Accept as qualified |
| AC12 resume same session | PASS | RUNTIME (native-id equality asserted) | — | Accept |
| AC13 no unauthorized access | PASS | ENTRY-GATE + runtime probes | Disposable boundary only (§4), not production-complete | Accept as qualified |
| AC14 no duplicate execution | PASS | RUNTIME (spawn_count 1→2→3, one per intentional run) | — | Accept |
| AC15 cleanup, no orphan | PASS | RUNTIME (report + volume/process checks) | — | Accept |
| AC16 A04–A09 unchanged | PASS | CHECKSUM (recomputed §10) | — | Accept |
| AC17 no production touch | PASS | SOURCE/RUNBOOK + attestation | — | Accept |
| AC18 no commit/push/deploy | PASS | GIT (HEAD/status verified) | — | Accept |

Residuals that are **not** original ACs (not evidenced, carried to E02):

| Residual | Status |
|---|---|
| Kernel-enforced per-workspace filesystem isolation | NOT EVIDENCED (cwd/task-scope only, §4) |
| Per-domain/provider network egress enforcement | NOT EVIDENCED (single-purpose construction only, §4) |
| Full distinct-UID lifecycle (cancel/restart across uids) | NOT RUN (POC01.1 limitation, unchanged) |
| Independent model-ID verification | NOT VERIFIED (§3) |
| Standalone numeric resource-authorization document | NOT EVIDENCED as separate artifact (§5) |

Closeout acceptance (this addendum): CA01–CA15 all **PASS** by
construction of this document — originals inspected (§2), attestation
vs runtime separated (§3, §5), no unsupported billing claim (§3),
workspace/network bounds stated precisely (§4), resource profile vs
authorization distinguished (§5), interrupt/resume preserved without
overclaim (§6), AC matrix reconciled without deleting valid PASSes
(above), residuals recorded (§8), exactly one new file (this
addendum), no source/config change, HEAD unchanged, no runtime/
Docker/build/model activity, final report + TODO updated (§7–§10).

## §8 Residual Risk and E02 Carry-Forward

Hardening backlog for E02 (recorded, not started):

1. Independently capture native model ID and provider route.
2. Kernel-enforced workspace isolation.
3. Explicit network egress policy (per-domain/provider enforcement).
4. Distinct-UID full lifecycle verification (cancel/restart across uids).
5. Resource authorization documented numerically in the governing mandate.
6. Streaming, reconnect, event replay, and uncertain-command handling — POC-07 scope.
7. Production-grade authentication and exposure policy for the CP.

## §9 PM Decision

**Recommendation: accept POC-03 as TECHNICAL PASS** on the basis of:
native execution proven, native identity proven, event provenance
proven (stream + independent export), actual output proven
(content + SHA-256), interrupt and verified cleanup proven, resume
on the same native session proven, no automatic redispatch,
A04–A09/POC01/POC02 unchanged. Acceptance must carry the §7
qualifications verbatim: AC02 rests on administrator attestation for
the free-default route with model ID not independently verified;
AC03/AC13 are disposable-boundary results, not production isolation;
AC11 carries the `saw_sleep_in_output=false` observation bound.
Acceptance does **not** assert that production security requirements
are complete, and it authorizes no repetition of POC-01, POC-02, or
POC-03.

## §10 Final Repository Integrity

- HEAD: `ba0cf015288a7d6ae7cd08c742693875d60c6cef` (unchanged);
  branch `main`; `git status --porcelain` shows only `?? poc/`.
- A04–A09 lockfiles recomputed identical to all prior baselines
  (`215793c8…`, `7cf31e6a…`, `61b6baa5…`, `e0ee16f7…`, `f6010f08…`,
  `1bd0cf71…`); POC01.1 report `bec5e670…`, POC02.2 report
  `8aa1d639…`, A09.2.4 report `34e6d897…` unchanged.
- Files created by this closeout: **exactly one** —
  `poc/e01/poc-03-opencode-core/AHQ-E01-POC03-CLOSEOUT-EVIDENCE-ADDENDUM.md`
  (this file). No source, configuration, lockfile, or prior report was
  modified; no commit, push, merge, checkout, reset, or branch
  operation was performed.
