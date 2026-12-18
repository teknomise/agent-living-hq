# AHQ-E01-POC03 — Isolation Entry Gate (one targeted review)

Date: 2026-12-14. Scope: this review only; it does not reopen POC-06.1
architecture. No standalone POC-06.1 evidence file exists in this
repository (searched 2026-12-14: only roadmap references). The gate
therefore rests on the accepted runtime evidence of A02–A09, POC-01.1
and POC-02.2 in this repo, plus the POC03-specific constraints below,
which Phase 2 of the runbook must demonstrate at runtime.

## Findings against mandate §5

| # | Check | Evidence / design constraint | Status |
|---|---|---|---|
| 1 | Approved disposable environment | All A04–A09/POC01/POC02 runtime ran in labelled disposable containers (2 vCPU, 4 GiB+swap, pids 128, `--cap-drop ALL`, `no-new-privileges`, read-only rootfs, named volumes, verified cleanup, container total unchanged 47). POC03 reuses exactly this pattern (README/CD runbook). | PASS (by accepted evidence + runbook) |
| 2 | Synthetic workspace isolated from real data | POC03 workspace is created inside the disposable volume (`…/poc03run/workspaces/ws1|ws2`); no host project path is mounted. The test writes only README/TASK fixtures there. | PASS (design; runtime asserts path) |
| 3 | Host home / unrelated credentials not exposed | No host home mount. The only credential material entering is the administrator's own `auth export` for the single authorized OpenRouter route, imported inside the disposable HOME and destroyed with the volume at cleanup. `service.json`, session DB and other host state are **not** copied. Binary and `opencode.jsonc` are copied file-to-file by the administrator without agent inspection of contents. | PASS (design; method approved by admin/PM 2026-12-14) |
| 4 | Docker socket / privileged host access unavailable | No socket mount, no privileged mode, `--cap-drop ALL`; libcontainer default device set only. Runtime probe in runbook lists mounts and `/var/run/docker.sock` absence. | PASS (design; runtime probe) |
| 5 | UID/GID boundaries preserved | Tests run uid/gid 1000:1000; IPC dir `0710`/socket `0660` as in A09; distinct-UID IPC+spawn already proven in POC01.1 Phase 2b. POC03 does not weaken any of it (adapter is inside the Executor, still behind the same pin verification). | PASS |
| 6 | Cannot write outside designated workspace | **Bounded honestly:** kernel-level confinement is the container boundary (read-only rootfs; only the disposable run-volume writable). Within that volume the OpenCode process shares the Executor uid, so directory-level write confinement inside the volume is by cwd + task scope, not a separate kernel policy. There is no path from the workload to host files. If PM requires per-directory kernel confinement (e.g. bubblewrap/userns), that is a separate decision — recorded here rather than silently assumed. | PASS at container boundary; directory-level = design constraint, disclosed |
| 7 | Unnecessary external network denied | Phase 2 container has **no published ports** and no inbound routes; the only egress is the single-purpose container's NAT for the OpenCode provider route (OpenRouter). CP/Executor/test harness themselves bind loopback only and make no external calls. This is restriction-by-construction (one workload, one provider config, no other credentials), not per-domain firewalling. | PASS as bounded; per-domain firewall NOT RUN |
| 8 | Provider connectivity restricted to permitted route | Single imported OpenRouter credential set; model pinned by admin via `POC03_MODEL` (no default, no fallback: unset model = test BLOCKED, never a guessed/paid route). Admin attestation 2026-12-14: existing authorized OpenRouter route, no purchase/activation/fallback. **Update 2026-12-15 (admin instruction): use OpenCode's built-in default (free) model — `POC03_MODEL` left empty means no `--model` flag is passed and the native runtime's own default selection is recorded from its events.** | PASS (attested, as updated) |
| 9 | A09 Option B remains in effect | Executor reuses the A09 ledger/identity/framing modules verbatim; DISPATCH_ATTEMPTED-before-spawn and fail-closed UNKNOWN recovery unchanged. | PASS |
| 10 | No Option A claim | Cgroup anchoring is not used in POC03 code or runbook; documented as deferred to E02. | PASS |

## Gate result

**PASS** — proceed to implementation and administrator runtime, subject
to the two disclosed bounds (item 6 directory-level confinement is
by-design inside the container boundary; item 7 egress is
single-purpose-container restriction, not a firewall). Provider/model
must be pinned by the administrator via `POC03_MODEL` at runtime;
without it the native test is BLOCKED by construction. No model
invocation by the agent has occurred or will occur outside the
administrator-run disposable execution.
