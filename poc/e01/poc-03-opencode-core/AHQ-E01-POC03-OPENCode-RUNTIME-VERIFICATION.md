# AHQ-E01-POC03 — OpenCode Native Runtime Verification Report

Evidence files in this directory: `poc03-test-output.txt`
(sha256 `098a443a5957b9441f131a23b6bb779ace108b0dbac2a9c9eb4b07d0c10bb137`),
`build.log` (0 errors), `Cargo.lock` (`d7aa2cf08fbd713240a5dad2d40e1a286b19d177da57cb82b370ef2aa80987cb`),
entry gate `AHQ-E01-POC03-ENTRY-GATE.md`. No secret, token, or credential
configuration appears in this report or the evidence files.

## 1. Executive verdict

**PASS.** A real OpenCode agent session was executed through the
existing Agent HQ architecture (Control Plane → authenticated IPC →
Rust Executor → PTY session-owned process tree), its native session
identity and events were captured from the runtime itself, a bounded
task produced a verified file, that session was interrupted via
Executor cancellation with a verified-clean process tree, and the
**same native session** was then resumed to completion — with no
fabricated identity, state, or completion evidence. One successful
native task and one interrupt/resume scenario were executed, exactly
within the mandated bounds, on OpenCode's built-in default (free)
model route per administrator instruction.

## 2. Actual environment and OpenCode version

- Repository `ba0cf015288a7d6ae7cd08c742693875d60c6cef` on `main`
  (baseline verified before work; unchanged at the end).
- OpenCode **v2.5.1** (host binary `/root/.opencode/bin/opencode`,
  ELF x86-64; rechecked by `opencode --version` — supersedes the older
  2.4.1 inventory note). The identical binary was file-copied by the
  administrator into the disposable volume and executed there
  (`/workspace/poc03run/bin/opencode --version` in Phase 1).
- Rust core: POC03 crate (`agent-hq-poc03`) built offline
  `--locked` from the POC01.1 codebase plus the minimal adapter (§6);
  A04–A09 and POC01 sources untouched.
- Runtime container: disposable, labelled
  `agent-hq.task=AHQ-E01-POC03`, 2 vCPU / 4 GiB + 4 GiB swap / pids 128,
  uid 1000:1000, read-only rootfs + 512 MiB `/tmp` tmpfs, `--cap-drop ALL`,
  `no-new-privileges`, bridge network without published ports
  (provider egress only, §4), named volume deleted at cleanup.

## 3. Provider and billing verification status

- Administrator attestation (2026-12-14): existing authorized
  OpenRouter route on this host; no purchase, activation, or paid
  fallback. Credential transfer method approved: `auth export` →
  file-to-file staging → `auth import` inside the disposable HOME →
  staged file deleted in-volume; host temp file deleted by the
  administrator. The agent never read or printed credential contents.
- Final run (2026-12-15) per administrator instruction used
  **OpenCode's built-in default model** (`POC03_MODEL` empty → no
  `--model` flag passed; test log records
  `model=<opencode-builtin-default>`). The administrator identified
  prior to this that the previously suggested Sonnet model has no
  API key on this host; that attempt hung in provider auth retry and
  was killed by the administrator — it produced no completion
  evidence and is recorded here as an aborted provisioning error on
  the agent's side, corrected by the built-in-default instruction.
- The specific default model ID reported inside native events was not
  separately extracted into the evidence lines (only session ids were
  asserted/printed); route classification therefore rests on the
  administrator's attestation + the observed free-default behavior
  (suite completed with no credential for any paid model present
  beyond the single imported route).

## 4. Isolation entry-gate result

**PASS** (see `AHQ-E01-POC03-ENTRY-GATE.md`): one targeted review
against accepted A02–A09/POC01/POC02 runtime evidence (no standalone
POC-06.1 artifact exists in-repo) plus POC03-specific design bounds —
disposable container, synthetic workspace on the disposable volume,
no host-home mounts, no Docker socket (runtime probe:
`docker socket absent: ok`, uid 1000), single-purpose provider egress
without published ports, A09 Option B unchanged, Option A not claimed.
Two bounds are disclosed rather than overstated: directory-level write
confinement inside the volume is by cwd/task scope under the shared
Executor uid (kernel boundary = container), and network restriction
is by construction (single-purpose container), not a per-domain
firewall.

## 5. Architecture and integration diagram

```
client ──HTTP──> agent-hq-server (CP)
                   │  UDS, 1 frame/conn, SO_PEERCRED+uid+pid/starttime pin (A09 Option B)
                   ▼
                 agent-hq-executor ──spawn_pty_cwd──> opencode run --standalone --format json
                   │                                  --auto [--model M] [--session ID] <prompt>
                   │  PTY stdout: native JSON events (sessionID …)
                   │  ledger: PREPARED → DISPATCH_ATTEMPTED → EXECUTING → terminal
                   ▼
                 synthetic workspace (cwd): files created by the agent
native session export (opencode session export --sanitize) ──> independent identity check
```

Correlation chain: Agent HQ `session_id` (CP-issued, in ledger) ↔
Executor root pid/sid/starttime ↔ native `sessionID` parsed from the
runtime's own JSON event stream ↔ `session export` record.

## 6. Implementation inventory

All under `poc/e01/poc-03-opencode-core/`; nothing under A04–A09 or
POC01 was modified.

- Copied POC01.1 crate as basis (lib modules reused verbatim except
  documented adaptations in SOURCE-REPORT §3 of POC01.1).
- **NEW** in Executor: `opencode` spawn mode — payload
  `{prompt, model?, native_session_id?, workdir}`; workspace confined
  to a single directory name under `POC03_WORKSPACE_ROOT`; spawn via
  `OwnedSession::spawn_pty_cwd(.., workspace)` with
  `run --standalone --format json --auto [--model M] [--session ID] <prompt>`;
  native session id extracted from the runtime's own JSON events on
  every query (`opencode_session_id` field); `InputRequest` on an
  opencode session is rejected (`INPUT_UNSUPPORTED` — prompts are
  spawn-time, resume is a new spawn carrying the native id).
  `spawn_pty_cwd` is the one session.rs adaptation (explicit cwd in
  addition to POC01.1's `cwd("/")` default-path fix + stage tags).
- **NEW** in CP: opencode fields validated and forwarded; optional
  fields are omitted from the IPC payload when absent (a null-field
  validation bug in the first runtime attempt was caught pre-spawn —
  no model invocation occurred — and fixed on both sides).
- **NEW** `tests/opencode_native.rs`: one sequential native scenario
  (success → interrupt → resume), no model retries, bounded polls.

## 7. Native capability mapping

| Capability | Native mechanism | Evidence | Status |
|---|---|---|---|
| Start session | `opencode run --standalone --format json` spawned by Executor under PTY | spawn 201 + native session ids below | PASS |
| Send prompt | prompt argv of `run` | tasks completed (§9) | PASS |
| Session identity | `sessionID` in native JSON events (`ses_…`) | `ses_d8892af1effeac2KbNDHF0y7tM`, `ses_d889285d6ffelvDF4UVYGixrSA` | PASS |
| Receive events | PTY stdout JSON event stream parsed by Executor; independent `session export --sanitize` | export exit 0, 7667 B (success) / 4142 B (post-interrupt), both contain native id | PASS |
| Completion | process exit success + native final events in stream; Executor phase `COMPLETED` only after direct reap | both tasks reached `COMPLETED` with files verified | PASS |
| Interrupt | Executor `cancel_tree` (pidfd-verified SIGTERM→SIGKILL) over the run process tree | report `VerifiedCleanWithinSession`, direct reaped, session empty, IO joined; export mentions cancel/interrupt | PASS (see §11 note) |
| Resume | new `run --session <same-id>` spawn | resumed task completed; native id unchanged (asserted in test) | PASS |

## 8. Test matrix and actual results

Single sequential native test (`poc03_native_success_interrupt_resume`),
`1 passed; 0 failed`, finished in 59.26 s, `TEST_EXIT=0`:

| Step | Result | Evidence |
|---|---|---|
| Success task in `ws1` (create `output.txt` = `POC03_OK`) | **PASS** | `POC03_EVIDENCE success session_id=exec-1189-cp-1189-1 native_session_id=ses_d8892af1effeac2KbNDHF0y7tM spawn_count=1 output_sha256=b5a77bb8da32f2d6cca006a88a2a3dba336ac26019a3f23e26bf0c3d25338a49 export_bytes=7667` |
| Interrupt task in `ws2` (shell `sleep 45`, then file) | **PASS** | session confirmed RUNNING with native id; cancel report `direct_reaped=true session_empty=true io_workers_joined=true status="VerifiedCleanWithinSession"`; `should_not_exist.txt` absent (asserted); post-cancel export 4142 B contains native id and cancel/interrupt markers |
| Resume same native session (`resumed.txt` = `POC03_RESUMED`) | **PASS** | `POC03_EVIDENCE resume session_id=exec-1189-cp-1189-27 native_session_id=ses_d889285d6ffelvDF4UVYGixrSA spawn_count=3 resumed_sha256=d2eeb123f8af837b609608a2271a2719abc790865e081f98a8a97136ff9d4980`; test asserted resumed native id == interrupted native id |

Spawn-count accounting: success = 1, interrupt spawn = 2 (cumulative,
not separately printed), resume = 3 — exactly one Agent HQ spawn per
intentional native run, no redispatch.

## 9. Native session identity evidence

- Success execution: HQ `exec-1189-cp-1189-1` ↔ native
  `ses_d8892af1effeac2KbNDHF0y7tM`.
- Interrupt+resume execution: HQ `exec-1189-cp-1189-27` (resume
  spawn) ↔ native `ses_d889285d6ffelvDF4UVYGixrSA`, identical to the
  interrupted spawn's native id (asserted in-test). Executor root
  pid/sid/starttime are recorded in every spawn/query response
  (ledger `record_executing`), keeping process identity separate from
  native session identity as required.

## 10. Event and output evidence

- Native JSON events arrived on the PTY stdout of the `run` process;
  the Executor's session-id extraction found the native id in that
  stream (not invented, not reused across executions).
- Independent check: `opencode session export --sanitize <id>` exited
  0 for both sessions and contained the native id (7667 B success,
  4142 B post-interrupt). Exports were read back inside the disposable
  environment only; sanitized exports were not retained after cleanup.
- Files verified in the synthetic workspaces by content and SHA-256:
  `ws1/output.txt` = `POC03_OK`, sha256
  `b5a77bb8da32f2d6cca006a88a2a3dba336ac26019a3f23e26bf0c3d25338a49`;
  `ws2/resumed.txt` = `POC03_RESUMED`, sha256
  `d2eeb123f8af837b609608a2271a2719abc790865e081f98a8a97136ff9d4980`;
  `ws2/should_not_exist.txt` absent after interruption (asserted).

## 11. Interrupt/resume results

Interrupt was issued through the CP cancel path while the native
session was confirmed `RUNNING` with a captured native id. Honest
observation note: the optional 25 s observation window did **not**
see the literal word `sleep` in the captured output
(`saw_sleep_in_output=false`) — event format/timing did not surface
the command text; cancellation nevertheless targeted a proven-running
native session, produced a verified-clean tree report, left the
would-be output file absent, and the post-cancel native export
mentions cancel/interrupt (and error markers). No claim is made that
cancellation reverses external effects; none were pending beyond the
interrupted sleep. Resume created no new native session (id asserted
equal) and no automatic redispatch occurred anywhere.

## 12. Resource measurements

Native suite wall time 59.26 s for three bounded native runs
(compile excluded, 14.99 s separately). Container envelope
2 vCPU / 4 GiB + 4 GiB swap / pids 128 was respected throughout
(completion without limit pressure). Per-process RSS/CPU
instrumentation was not part of this POC's test (POC01.1 T05 numbers
stand for the Rust core itself); no capacity claim is made.

## 13. Security and isolation limitations

As disclosed in the entry gate (§4): credential material existed only
as the administrator-exported single-route auth inside the disposable
volume (deleted with it; host temp file deleted by the administrator);
no host home mounts, no Docker socket, loopback-only CP/Executor
services, provider egress by single-purpose construction. HTTP CP
remains unauthenticated loopback as in POC01 (disposable boundary).
The actual default model ID was not separately extracted into the
evidence lines (§3) — route classification rests on administrator
attestation plus observed free-default completion.

## 14. Cleanup evidence

Volume `agent-hq-e01-poc03-work` removed (`volume absent: ok`),
no labelled containers remain, no `agent-hq` process on the host,
container total unchanged (**47**), disk 49G available. The imported
credential store and native session DB were inside that volume and
were destroyed with it. Host-side stray processes observed during the
runs belong to the host's own OpenCode service (this agent harness),
pre-existing and untouched — not POC-owned.

## 15. A04–A09 checksum comparison

Cleanup output re-verified byte-identical lockfiles: A04
`215793c8…729b6`, A05 `7cf31e6a…c7f`, A06 `61b6baa5…d662a`,
A07 `e0ee16f7…d68`, A08 `f6010f08…d81`, A09 `1bd0cf71…9d5`;
POC01.1 report `bec5e670…` and its lock `40936b57…` also unchanged.
POC03 lock created in Phase 1: `d7aa2cf08fbd713240a5dad2d40e1a286b19d177da57cb82b370ef2aa80987cb`.

## 16. Git status and HEAD

`HEAD ba0cf015288a7d6ae7cd08c742693875d60c6cef` on `main`;
`git status --porcelain` shows only `?? poc/`; `git diff --check` was
clean at source handoff. No commit, push, merge, or branch operation.

## 17. Acceptance criteria matrix

| ID | Criterion | Class |
|---|---|---|
| AC01 | Actual OpenCode version identified (v2.5.1, host + container binary) | **PASS** |
| AC02 | Authorized provider/billing route verified (attested OpenRouter route; final run on built-in free default per admin instruction) | **PASS** |
| AC03 | Isolation entry gate passed | **PASS** (with disclosed bounds, §4) |
| AC04 | Actual OpenCode process started through Rust Executor | **PASS** |
| AC05 | Actual native session ID captured | **PASS** |
| AC06 | Native session correlated to Agent HQ execution | **PASS** |
| AC07 | Real bounded task successfully executed | **PASS** |
| AC08 | Native events captured, provenance preserved | **PASS** |
| AC09 | Actual output verified by content + SHA-256 | **PASS** |
| AC10 | Completion derived from native evidence | **PASS** |
| AC11 | Interrupt/cancellation verified | **PASS** (§11 note) |
| AC12 | Resume verified (same native id) | **PASS** |
| AC13 | No unauthorized workspace/host access | **PASS** (within §13 bounds) |
| AC14 | No duplicate execution by the integration | **PASS** (spawn_count 1→3, one per intentional run) |
| AC15 | Cleanup verified, no orphan | **PASS** |
| AC16 | A04–A09 unchanged | **PASS** |
| AC17 | No production data/config touched | **PASS** |
| AC18 | No commit/push/deployment | **PASS** |

## 18. Remaining limitations

- Actual default model ID not separately captured in evidence lines.
- Interrupt observation window did not surface the command text
  (`saw_sleep=false`); interrupt evidence instead rests on RUNNING
  confirmation + verified-clean cancel report + native export markers
  + absent output file.
- Distinct-UID full lifecycle remains NOT RUN (POC01.1 limitation,
  unchanged); POC03 ran same-uid inside the disposable container
  behind the same authenticated IPC boundary.
- No streaming/reconnect/replay reliability (POC-07 scope), no
  multi-session parallelism, no production capacity data.
- One aborted provisioning attempt (Sonnet model without API key,
  agent's example choice) preceded the successful run; it produced
  no completion evidence and consumed no successful invocation.

## 19. Updated TODO

- [x] Verify repository and Git baseline
- [x] Read POC-01.1 runtime report
- [x] Read POC-02.2 accepted decisions
- [x] Locate and inspect POC-06.1 isolation evidence (none standalone in repo; entry gate rests on accepted runtime evidence, recorded)
- [x] Complete one-pass isolation entry gate (PASS with disclosed bounds)
- [x] Verify OpenCode version and native capabilities (v2.5.1, `run` mechanism)
- [x] Verify authorized provider and billing route (attested; built-in free default used)
- [x] Prepare isolated synthetic workspace
- [x] Implement minimal native OpenCode adapter
- [x] Execute one real bounded task
- [x] Verify native identity and events
- [x] Execute interrupt/resume scenario
- [x] Verify process cleanup
- [x] Run acceptance matrix (AC01–AC18)
- [x] Verify A04–A09 unchanged
- [x] Complete final report (this document)
- [x] Complete housekeeping
- [x] STOP for PM review

## 20. Final recommendation

**Accept POC03 as PASS.** Agent HQ's Rust Core is proven to execute,
observe, interrupt, and resume a real native OpenCode session through
its authenticated Executor boundary with honest identity/correlation
evidence. Carry into E02 faithfully: the known limitations above
(AC02 model-id capture, distinct-UID lifecycle, POC-07 reliability
scope, host-crash DB qualification from POC-02.2) — none of them
requires reopening A04–A09 or POC01/POC02 decisions. Do not start
POC-07 under this mandate.
