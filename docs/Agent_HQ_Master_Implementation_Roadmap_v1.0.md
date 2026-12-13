# Agent HQ — Master Implementation Roadmap v1.0

**AHQ-MIR-001 | 13 December 2026 | Engineering handover baseline — submitted for acceptance**

Owner: Aris. Primary implementation agent: OpenCode. Development baseline: `/Users/aris/Documents/agent-hq-2` only. Source: approved AHQ-MSB-001 v1.0, AHQ-MPB-001 v1.0 subject to MSB supersessions, and Phase 3 discussions 3.1–3.7. MSB was accepted by Aris in conversation; its original file remains a draft-labelled historical copy. This roadmap is a consolidated plan, not a technical validation or authority to execute operations. Handbook AHQ-EEH-001 governs execution; AHQ-MANDATE-E00-001 is the proposed first bounded mandate.

## 1. Baseline and non-negotiable constraints

- Preserve the new frontend and its Industrial Intelligence identity: three floors, Office, Communication, Multi-Agent, one-row Unified HUD, Adaptive Control Dock, independent conversation panel. No user-facing DEMO, fabricated activity or metrics. Existing local fixtures may be used only in tests or explicitly internal development.
- Do not inspect, import, compare, merge or reuse the rejected `agent-hq` repository/concept. Confirm actual `agent-hq-2` baseline at E00. Prior reported refactor/tests are historical, not fresh evidence.
- Web frontend (React, TypeScript, Vite); native agents installed/executed on server; no workstation connector or desktop packaging as a core dependency. Single server first. Rust/Axum/Tokio, separate Control Plane and Executor, SDK, Linux/Nginx/systemd and rootless isolation remain candidates subject to feasibility.
- SurrealDB primary, intended Community Edition subject to license/version validation. PostgreSQL is a technology fallback ONLY after explicit decision; no dual implementation, dual write or automatic failover.
- Existing permitted subscriptions/configurations only. OpenCode uses existing configuration, Codex supported ChatGPT Plus authentication, Claude Code official unmodified interactive CLI. No Agent SDK for Claude, separate paid inference API, unofficial authentication, credential extraction, automatic paid fallback or extra credit. Stop if billing route or entitlement is uncertain. Team account ownership/commercial terms deferred; do not assume sharing.
- Intelligent Session Management first. Shared Project Knowledge, Native Skills Management, Smart Agent Memory, individual Self Improvement, Anti-Slop, actual inter-agent messaging/consultation/cross-check are mandatory M01 outcomes. Native runtimes discover/load/invoke skills; HQ manages inventory, distribution, compatibility and governance. No custom skill execution or coding engine.
- Do not add new milestones or reduce agreed scope without Aris's decision. M00 is preparation, not a fourth product milestone. No speculative enterprise services, vector DB, message broker, distributed executor, automatic CI/CD or infrastructure purchase.

## 2. Epics, dependencies and exit outcomes (3.1–3.2)

Hard dependencies refer to minimum required contracts, not necessarily full epic completion. Integration/release gates remain mandatory. Start only work packages authorized by the owner. Partial POC results do not constitute milestone completion.

| Epic | Milestone | Required predecessor / integration dependency | Exit outcome |
|---|---|---|---|
| E00 Baseline & Engineering Readiness | M00 | None | Actual new repo inventory and baseline checks, remaining work and authoritative docs identified (G01). |
| E01 Technical Feasibility | M00 | E00 | Nine POCs, evidence and decisions; Gate A unlocks E02/E03, B/C gate later integration (G02–G05,G16). |
| E02 Application & Security Foundation | M00 | Gate A | Minimum authenticated web/server/DB/executor with scoped registered workspace and observable API (G06,G16–G17). |
| E03 Native OpenCode Integration | M01 | E02 | Actual browser-to-OpenCode bounded task, actual output, native identity, work/evidence and continuity (G04–G06,G09). |
| E04 Intelligent Session Management | M01 | E03 | Concurrent managed sessions, safe reservation, resource control, command ledger, recovery and attention (G06–G07,G17,G22). |
| E05 Living Office & Real-time Experience | M01 | E03 core; E04 state contracts for full integration | Three modes share observed state, truthful Office and HUD, preserved artwork/UX, terminal and a11y (G08,G17). |
| E06 Codex & Claude Code Integration | M01 | E04 core, Gate B | Actual native tasks on all three runtimes; provider-specific capability matrix (G04–G07). |
| E07 Shared Knowledge & Native Skills | M01 | E02; Gate C component proofs; E06 for all-provider verification | Humans and agents retrieve same current knowledge; native skill discovery/use and managed revision (G10,G14). |
| E08 Smart Memory & Self Improvement | M01 | E03 and E07 core; Gate C learning proof; E06 for all-provider verification | Every agent demonstrates scoped persistent lessons and later application; evaluation (G11–G12,G21). |
| E09 Inter-Agent Collaboration | M01 | E04, E06, E07 core, Gate C messaging proof | Actual native request/response, safe delivery, durable inbox, cross-check and limits (G15–G16). |
| E10 Anti-Slop & Personal HQ Release | M01 | E03–E09 and relevant foundation gates | Integrated personal pilot, evidence-based acceptance, recovery and security (all relevant G01–G18,G21–G23). |
| E11 Organization & Workforce | M02 | E02; M01 acceptance before rollout | Separate user accounts, organization/team/membership, scope and isolation (G19). |
| E12 Collaborative Project Management | M02 | E11, E03 work core | Shared projects, assignments, dependencies, Kanban and milestones (G09,G19). |
| E13 Human–AI Communication | M02 | E11,E09 | Human chat, project channels, meetings, handover and collective learning (G15,G19). |
| E14 Engineering Governance & Team Release | M02 | E10–E13 | Policies, independent review, decisions, approval, audit and team pilot (G13,G16–G19,G23). |
| E15 Product & Roadmap | M03 | E12; M02 acceptance before M03 rollout | Goals, product discovery, requirements, roadmap and portfolio (G20). |
| E16 Agile & Integrated SDLC | M03 | E12,E15 requirement core | One Living Work Item across backlog, sprint, SDLC and evidence (G20). |
| E17 Release & Delivery | M03 | E14,E16 work/evidence core | Release candidates, actual deployment evidence, incident and rollback (G18,G20). |
| E18 Engineering Intelligence | M03 | E08,E14–E17 relevant data | Reproducible metrics, observations and evidence-based insights (G21–G23). |

First-value path: E00 → E01 Gate A → E02 → E03 → CP02. M01 path: E04 core then E05/E06/E07 as their contracts permit; E08/E09 can proceed independently with shared contracts; E10 integrates and verifies. Parallel tracks: runtime/execution (E03/E04/E06), experience (E05), collaborative intelligence (E07–E09). E07 knowledge core may start after E02 without waiting for E06, but native verification cannot. No obligation to run all agents concurrently. No formal duration-based critical path until effort, capacity and quota evidence exist. Protect each writer's workspace and shared migrations.

Cross-cutting from E00: evidence, Anti-Slop, truthful todo; from first native experiment: security, native billing, isolation; from E02: future ownership boundaries; from E03: recovery, work links and checkpoint foundation. Formal work item, stable session/command IDs, capability and runtime event contracts, authority, revisions, knowledge, message and evidence contracts evolve from actual vertical slices. No upfront exhaustive schema/framework.

## 3. Technical feasibility (3.3; E01)

Use disposable isolated environments, dummy secrets, synthetic data and bounded local tests. Every POC records hypothesis, exact versions/hardware/storage engine, command/procedure, actual outcomes, evidence, cleanup, resource usage, limitations, decision (Pass/Conditional/Failed/Blocked/Not Run) and stop condition. Conditional is only for non-critical limitations. Native live tests use existing allowed subscriptions with bounded requests and time; verify auth and billing route before use. Deterministic tests do not require model inference. No production access or global installations without separate authorization. Security containment precedes any native live run, not merely Wave 3.

| POC | Primary evidence requirements | Stop criterion |
|---|---|---|
| POC-01 Rust application/runtime (R01–R10) | HTTP, WebSocket, async process lifecycle, PTY input/output/resize, concurrent process identity, authenticated IPC, independent Control Plane restart, cancel/cleanup process tree, CPU/RAM/latency and real SurrealDB SDK operations. Evaluate Axum/Tokio/Serde/tracing/portable-pty/thiserror as needed. | Fundamental requirements demonstrated or material blocker recorded. No language comparison unless evidence warrants it. |
| POC-02 SurrealDB (DB01–DB18) | Actual persistent SDK connection/restart, strict schema, uniqueness, reference validation, atomic rollback, concurrent revisions and exclusive reservation, tenant access, graph and full-text scoped retrieval, live change/reconnect, migrations, consistent backup/restore, footprint/performance, license/version/edition. Test two independent connections with synchronized competing reservation attempts; exactly one grant, other rejected/queued. | G03 critical invariants satisfied; bounded fix if feasible; otherwise request PostgreSQL fallback decision. |
| POC-03 OpenCode (OC01–OC15) | Version/startup/internal endpoint/auth, real session/create/message/events/tools, native permission/input if supported, interrupt/discover/resume, skill/MCP, concurrent identity. Disposable bug-fix task with before/after diff and test evidence. | Actual native task and fundamental route verified. Unsupported optional features recorded. |
| POC-04 Codex (CX01–CX13) | Official App Server startup/handshake candidate, ChatGPT auth, real thread/turn/item stream, approvals, interrupt/resume, observed account state without token extraction, native skill/MCP, no paid fallback. Bounded architecture review task. | Official permitted route and essential capabilities demonstrated or blocker escalated. |
| POC-05 Claude Code (CL01–CL15) | Official interactive CLI via PTY, native subscription auth, input/output/ANSI/Unicode/resize, human permission response, supported hooks/lifecycle/tools, interrupt, detach/resume, concurrent terminals, native skill/MCP, safe delivery. Terminal text is not structured proof; never inject messages into permission prompts. | Actual CLI interaction, scope and safe delivery verified; if structured integration unavailable expose native terminal, do not fabricate. Essential missing capability requires decision. |
| POC-06 Isolation/security (S01–S14) | Non-root, deny out-of-scope read/write, cross-user isolation, symlink/process boundaries, dummy credential protection, CPU/RAM/process limits, restricted network, MCP revocation, emergency stop, native compatibility. | Negative tests pass before affected execution. No bypass to get a pass. |
| POC-07 Streaming/recovery (RT01–RT12) | Actual events, authorized subscribers, dedupe/revision ordering, detach/reconnect/snapshot, independent API restart, slow clients/output bursts bounded, uncertain command no retry, stale approval and revocation rejection. | Minimal stream/recovery proven for first slice; full tests before M01. |
| POC-08 MCP/native skills (MS01–MS10) | All providers actually call scoped tools; session identity, deny unauthorized retrieval, shared revision, native skill discovery/use, managed installation/non-overwrite and compatibility. Start with get_project_context, search_project_knowledge, get_relevant_lessons, submit_evidence, send_agent_message (only implement needed subset first). One compatible evidence-driven-review SKILL.md package. | Minimum capability proven; no proprietary skill loader. |
| POC-09 Collaborative intelligence (CI01–CI12) | Shared current decision, actual native message/consultation/correlation, correct/incorrect/inconclusive cross-check, persistent lesson/new session application, bounded loop, no authority expansion, superseded exclusion. Use disposable task with planted error; never deliberately break production. | Demonstrate learning and communication mechanism; long-term benefit evaluated later, not claimed from one run. |

### Gate sequence

- Gate A: minimum POC-01, POC-02, POC-03 core plus POC-06/07 minimum. Rust/SDK, critical DB integrity, permitted native OpenCode, actual OS boundary and safe process/IPC/stream verified. CP01-A foundation decision opens E02/E03; CP01 label remains foundation checkpoint, not a claim that all nine POCs passed.
- Gate B: actual authorized Codex/Claude official route and native capabilities (POC-04/05); provider-specific security prerequisites met. Required before E06 implementation expands.
- Gate C: POC-08/09 minimum MCP, native skills, knowledge, learning and actual communication; each related component proof gates its own expanded implementation in E07–E09. No circular requirement for completed E07–E09 to prove feasibility. Use small disposable fixtures, not full product.
- Each gate uses relevant G01–G23 below. POC-level successes do not waive final acceptance. Any deferred POC evidence remains tracked Not Run/Blocked; no silent skip. Max two remediation cycles without material progress on same blocker, then change evidence-based hypothesis or escalate. Stop when hypothesis answered.

Representative DB workload candidates: 10 organizations, 100 users/projects/profiles, 10k work items, 100k knowledge/memory, 1M durable events, 1/6/12/24 concurrent clients; scale progressively. Gateway synthetic workload may start at six sessions, 100 frames/s each, 512 B/frame (600 frames/s ~0.293 MiB/s raw; overhead excluded). Team target six humans, actual native concurrency determined by measurements. Record exact workload, versions, cache, durability, p50/p95/p99 and resource peaks. No hardware purchase or SLA implied.

## 4. Work-package register (3.5)

121 candidate packages across E00–E10, not 121 verified tickets or effort units. Preserve IDs for traceability; merge/split only with recorded mapping and unchanged scope. Each row defines a concrete output/acceptance focus, not a full authorization. Before dispatch create bounded work contract with exact dependencies, risk, evidence, reviewer and stop criteria using handbook. Unless stated, package inherits epic dependencies and security gates. Specialist/reviewer assignment follows routing and separation of duties; do not require all three agents for every task.

### E00

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E00.01 | Repository inventory & Git baseline | OpenCode | Actual path, revision or absence of Git, dirty tree, untracked ownership risk |
| E00.02 | Frontend, assets & dependency inventory | OpenCode | Actual modules, modes, art, scripts, dependency/lock state |
| E00.03 | Existing tests & regression baseline | OpenCode | Existing checks run or precise blocked reason, output evidence |
| E00.04 | Blueprint & engineering documentation | Codex | Locate authoritative sources, identify supersessions and gaps |
| E00.05 | Baseline Anti-Slop assessment | Codex | Concrete material gaps only; no speculative refactoring |

### E01

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E01.01 | Rust runtime & process management POC | Claude Code | POC-01 build, lifecycle and resource evidence |
| E01.02 | SurrealDB schema & transaction design | Claude Code | POC-02 proposed minimal schema and invariant strategy |
| E01.03 | SurrealDB integration & concurrency tests | OpenCode | POC-02 actual conflict, integrity, security and recovery results |
| E01.04 | Native OpenCode feasibility | OpenCode | POC-03 actual native task and capabilities |
| E01.05 | Native Codex feasibility | OpenCode | POC-04 actual permitted route and task |
| E01.06 | Native Claude Code feasibility | OpenCode | POC-05 actual interactive PTY task |
| E01.07 | Execution isolation implementation | OpenCode | POC-06 isolated disposable environment |
| E01.08 | Security boundary verification | Claude Code | POC-06 independent negative tests and risks |
| E01.09 | Streaming & recovery experiments | OpenCode | POC-07 replay, failure and backpressure evidence |
| E01.10 | MCP & native skills feasibility | OpenCode | POC-08 native usage and scoped calls |
| E01.11 | Collaborative intelligence feasibility | OpenCode | POC-09 actual messages and learning cycle |
| E01.12 | Performance & resource measurement | OpenCode | Reproducible workload, latency and limits |
| E01.13 | Technical decision consolidation | Codex | Gate A/B/C evidence, decisions and residual blockers |

### E02

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E02.01 | Rust application structure | OpenCode | Minimum buildable server/executor boundaries after Rust gate |
| E02.02 | SurrealDB production schema foundation | Claude Code | Ownership, strict minimum schema and invariants |
| E02.03 | Persistence adapter & migrations | OpenCode | Real scoped transactions and reproducible schema migrations |
| E02.04 | Human authentication | OpenCode | Secure session login and revocation |
| E02.05 | Workspace & resource ownership | OpenCode | Registered directory and access checks |
| E02.06 | Agent Profile & Routing Policy | OpenCode | Persistent identities and approved 23-area policy |
| E02.07 | Execution identity & authorization | OpenCode | Scoped grants and deny-by-default enforcement |
| E02.08 | Control Plane–Executor IPC | Claude Code | Authenticated restricted contract, process identity and failures |
| E02.09 | HTTP API & WebSocket foundation | OpenCode | Authenticated API and authorized state delivery |
| E02.10 | Structured logging & configuration | OpenCode | Validated startup config, redacted correlation logs |
| E02.11 | Foundation security review | Claude Code | Independent boundary checks and material findings |

### E03

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E03.01 | Runtime discovery | OpenCode | Actual OpenCode version/readiness and unsupported states |
| E03.02 | Native runtime adapter | OpenCode | Official server connection and capability handling |
| E03.03 | Native session lifecycle | OpenCode | Stable mapping and real create/discover |
| E03.04 | Message & event integration | OpenCode | Real native messages, correlated output, uncertain delivery |
| E03.05 | Permission & human input | OpenCode | Actual request identity and authorized response |
| E03.06 | Browser integration | OpenCode | Existing UI interacts with real session |
| E03.07 | Work context & evidence | OpenCode | Bounded work, owner, checkpoint and outcome links |
| E03.08 | Native continuity | OpenCode | Detach/reconnect and supported native recovery |
| E03.09 | First real engineering task | OpenCode | CP02 end-to-end actual bounded task and evidence |

### E04

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E04.01 | Persistent Session Registry | OpenCode | Stable native identifiers and ownership |
| E04.02 | Runtime Supervisor lifecycle | Claude Code | Process generation, cleanup and bounded termination |
| E04.03 | Session Scheduler & queue | Claude Code | Resource, authority and availability admission |
| E04.04 | Workspace write reservation | Claude Code | Exactly one managed writer, reconcile before release |
| E04.05 | Resource Manager | OpenCode | Measured enforceable limits |
| E04.06 | Command Ledger & deduplication | OpenCode | Persist before dispatch, uncertain no blind retry |
| E04.07 | Attention Manager | OpenCode | Personalized native requests and stale response rejection |
| E04.08 | Context checkpointing | OpenCode | Revision, evidence and remaining work |
| E04.09 | Recovery & reconciliation | Claude Code | Browser/API/executor/DB failures distinguished |
| E04.10 | Quota-aware execution control | OpenCode | Hold on observed limit, no extra billing |
| E04.11 | Concurrency & recovery tests | OpenCode | Independent concurrent and failure fixtures |

### E05

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E05.01 | Character & environment refinement | OpenCode | Verify existing work first; close remaining art/interaction gaps only |
| E05.02 | Unified application state projection | OpenCode | Same authoritative state across modes |
| E05.03 | Actual agent activity mapping | OpenCode | Observed states and honest unknowns |
| E05.04 | Unified HUD & Needs You integration | OpenCode | Actual counts, dedupe and attention resolution |
| E05.05 | Communication Mode integration | OpenCode | Native transcript/terminal or supported structured state |
| E05.06 | Multi-Agent Mode integration | OpenCode | Correct session selection and concurrent control |
| E05.07 | Adaptive Control Dock integration | OpenCode | Context-sensitive real controls |
| E05.08 | Native terminal interface | OpenCode | PTY input/output/resize and authorized controller |
| E05.09 | Responsive design & accessibility | OpenCode | One-row HUD, keyboard, reduced-motion, independent panels |
| E05.10 | Visual & functional regression tests | OpenCode | Preserved three floors and real user journeys |

### E06

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E06.01 | Codex App Server adapter | OpenCode | Official protocol verified on installed version |
| E06.02 | Codex thread & turn lifecycle | OpenCode | Real identity, creation and supported recovery |
| E06.03 | Codex native events & approvals | OpenCode | Correlated actual events and native requests |
| E06.04 | Codex authentication & recovery | OpenCode | Permitted native auth, readiness and reconciliation |
| E06.05 | Claude Code native PTY adapter | OpenCode | Official interactive CLI, no SDK/paid workaround |
| E06.06 | Claude Code terminal lifecycle | OpenCode | Authorized session input/output/resize/detach |
| E06.07 | Claude Code supported hooks integration | OpenCode | Only observed supported hook semantics |
| E06.08 | Claude Code safe interaction & recovery | OpenCode | No message injection into native permission request |
| E06.09 | Provider Capability Registry | OpenCode | Supported/unsupported/unverified/degraded evidence |
| E06.10 | Unified session management integration | OpenCode | Three providers, no invented parity |
| E06.11 | Multi-provider native verification | OpenCode | Actual bounded tasks and recovery tests |
| E06.12 | Subscription protection verification | Claude Code | Observed permitted billing routes and no fallback |

### E07

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E07.01 | Knowledge domain & authority design | Codex | Authoritative vs proposed and superseded revision rules |
| E07.02 | Knowledge schema & relationships | Claude Code | Scoped sources, revisions and references |
| E07.03 | Knowledge persistence & revisions | OpenCode | Current record and history consistency |
| E07.04 | Human Knowledge Center | OpenCode | Browse/search/update authorized records |
| E07.05 | Scoped knowledge search | OpenCode | Relevant current results, no cross-scope leakage |
| E07.06 | Agent HQ MCP foundation | OpenCode | Session-bound scoped read and controlled submissions |
| E07.07 | Native Skills Discovery | OpenCode | Inventory existing provider-native skills |
| E07.08 | Managed Skills Library | OpenCode | SKILL.md packages, ownership and revisions |
| E07.09 | Skill distribution & compatibility | OpenCode | Authorized install without unmanaged overwrite |
| E07.10 | Native skill invocation verification | OpenCode | Actual use evidence per provider |
| E07.11 | Knowledge & skill security review | Claude Code | Provenance, scope and script privilege tests |

### E08

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E08.01 | Memory architecture & lifecycle | Codex | Scoped working/episodic/semantic/procedural memory |
| E08.02 | Memory schema & provenance | Claude Code | Validity, revision, authority and source |
| E08.03 | Memory persistence | OpenCode | Persistent scoped records and lifecycle |
| E08.04 | Scoped memory retrieval | OpenCode | Relevant current lessons, deny revoked/superseded |
| E08.05 | Context Assembly | OpenCode | Mandatory constraints preserved under budget |
| E08.06 | Context restoration & handover | OpenCode | Approved explicit transfer without native secrets |
| E08.07 | Mistake & outcome capture | OpenCode | Observed evidence, distinct expected failures |
| E08.08 | Reflection workflow | OpenCode | Bounded individual learning for each agent |
| E08.09 | Lesson validation methodology | Claude Code | Concrete actionable lesson and evidence criteria |
| E08.10 | Lesson retrieval & future application | OpenCode | Actual subsequent use with linkage |
| E08.11 | Memory Inspector | OpenCode | Correct, revoke, supersede and inspect authorized data |
| E08.12 | Learning effectiveness evaluation | Claude Code | Comparable tasks, confounders and honest result |
| E08.13 | Engineering knowledge consolidation | Codex | Promote validated shared knowledge, avoid duplication |

### E09

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E09.01 | Communication domain & protocols | Codex | Message/request/approval distinct, correlation and scope |
| E09.02 | Agent discovery & capability lookup | OpenCode | Authorized available candidates |
| E09.03 | Durable Agent Inbox | OpenCode | Offline requests persisted without fake delivery |
| E09.04 | Authorized message delivery | OpenCode | Actual safe delivery to correct native session |
| E09.05 | Scheduler-aware consultation | OpenCode | Queue when busy/permission/limited |
| E09.06 | Cross-check request & response | OpenCode | Claim, revision, evidence and verdict correlation |
| E09.07 | Evidence sharing | OpenCode | Scoped references, no unauthorized disclosure |
| E09.08 | Task coordination & handover | OpenCode | Bounded supervised coordination |
| E09.09 | Human-visible discussion interface | OpenCode | Actual messages and outcomes |
| E09.10 | Communication limits & escalation | OpenCode | Loop budgets and Needs You |
| E09.11 | Cross-agent security verification | Claude Code | No impersonation or privilege escalation |
| E09.12 | Independent cross-check evaluation | Claude Code | Correct/incorrect/inconclusive cases |

### E10

| ID | Work package | Primary | Required output / acceptance focus |
|---|---|---|---|
| E10.01 | Anti-Slop policy & guard architecture | Codex | Enforceable controls vs advisory findings |
| E10.02 | Execution Contract enforcement | OpenCode | Scope, authorization and stop constraints |
| E10.03 | Scope & Evidence Guard | OpenCode | Observed changes and mandatory proof |
| E10.04 | Retry & Communication Loop Guard | OpenCode | Bounded retries and consultation |
| E10.05 | Review & Completion Guard | OpenCode | Material findings, no endless audit |
| E10.06 | Findings-to-learning integration | OpenCode | Verified reusable lessons |
| E10.07 | Integrated quality verification | Claude Code | Independent relevant G01–G18/G21–G23 checks |
| E10.08 | Performance verification | OpenCode | Actual workload and resource metrics |
| E10.09 | Deployment preparation | OpenCode | Reproducible versioned release candidate, not deployment |
| E10.10 | Backup & recovery verification | OpenCode | Coordinated restore and reconciliation |
| E10.11 | Independent release verification | Claude Code | Exact artifact/revision evidence and blockers |
| E10.12 | Final Anti-Slop review | Codex | Scope, claims and completion consistency |
| E10.13 | Documentation & knowledge consolidation | Codex | Authoritative current docs and limitations |
| E10.14 | Personal dogfooding & acceptance | Aris | Real authorized pilot and M01 gate decision |

### Forward backlog (detail after preceding milestone)

| Epic | Work streams | Primary |
|---|---|---|
| E11 | Separate accounts, invitations, teams, memberships, RBAC, shared workforce | OpenCode |
| E12 | Shared projects, multi-repo, assignments, Kanban, dependencies, blockers, milestones | OpenCode |
| E13 | Human messaging, project channels, meetings, notifications, shared learning | OpenCode |
| E14 | Policies, approvals, decisions, independent review, quality gates, scoped audit | Codex design; OpenCode implementation |
| E15 | Products, goals, discovery, requirements, roadmap, portfolio | Codex analysis; OpenCode implementation |
| E16 | Backlog, sprint, goal, capacity, retrospective and integrated SDLC | Codex design; OpenCode implementation |
| E17 | Release candidates, deployment governance, incidents and recovery | OpenCode |
| E18 | Reproducible metrics, analytics, insights, evaluations and recommendations | Codex design; OpenCode implementation |

Claude Code covers database design, complex Rust, technical research, security, independent review, test quality, release verification and deep root cause as relevant; use authorized alternative independent reviewer when duties conflict. No auto provider reassignment or inference fallback.

## 5. Milestone scope & acceptance (3.4)

### M00 foundation (E00–E02)

Minimum: new repo baseline, authoritative documents, Rust and SurrealDB critical feasibility, OpenCode proof, security/IPC, real authenticated API and persistence, registered directory, agent profile/routing and WebSocket foundation. No full organization or PM. M00-01 repo inventory/Git/checks; -02 actual Rust POC; -03 DB concurrency/security/recovery; -04 native OpenCode; -05 negative isolation tests; -06 restricted IPC; -07 actual authentication/persistence; -08 real browser/API interaction; -09 reproducible checks. Gate A opens E02; Gate B/C remain tracked for later milestones. Exit: E03 prerequisites met, no unresolved critical blocker.

### M01 Personal Engineering HQ (E03–E10)

One human owner; secure login, personal workspace and registered projects/repositories; persistent agent profiles, actual native sessions of all three providers, supported native interaction and truthful capability status, scheduler/command ledger/attention/recovery/resource controls; all three UI modes preserve baseline art and independently usable conversation/terminal; basic work ownership, mandate, todo, evidence, checkpoint and acceptance. Shared Project Knowledge human browse/search/edit and agent MCP retrieval; provenance/current revision; native skill inventory, compatible distribution and actual invocation; Smart Memory with all four types, authorized handover and correction; each agent learns individually; supervised messaging, consultation, cross-check, offline inbox and basic text discussion; Anti-Slop execution/scope/evidence/review/loop/completion guards. Security and engineering evidence from first exposure. No public demo, full team management, portfolio/Scrum, enterprise SSO, skill marketplace, custom model training, autonomous workforce, distributed cluster or desktop app.

| Gate | Required acceptance | MSB |
|---|---|---|
| M01-01 | All three actual official native integrations | G04–05 |
| M01-02 | Subscription-only, no automatic extra billing | G04 |
| M01-03 | Bounded real engineering work with evidence | G05,G09 |
| M01-04 | Native session identity never confused | G06 |
| M01-05 | Concurrent scheduling, limits, exclusive managed writer | G06,G22 |
| M01-06 | Detach, reconnect, restart and honest recovery | G07 |
| M01-07 | Truthful observed Office, counters, attention | G08 |
| M01-08 | Three modes share session state | G08,G17 |
| M01-09 | Human owner, work scope/revision and evidence | G09 |
| M01-10 | Human and authorized agents retrieve same current knowledge | G10 |
| M01-11 | All three use compatible native skills | G14 |
| M01-12 | Persistent scoped memory and context restoration | G11 |
| M01-13 | Each agent reflects, records and later applies lesson | G12,G21 |
| M01-14 | Actual cross-provider request and response | G15 |
| M01-15 | Independent cross-check of actual evidence | G15 |
| M01-16 | Anti-Slop scope/evidence/retry/completion, false-positive handling | G13 |
| M01-17 | Authorization and OS isolation negative tests | G16 |
| M01-18 | Realtime recovery, dedupe, revocation, slow client | G17 |
| M01-19 | Measured resource and latency | G22 |
| M01-20 | Reproducible deployment and tested rollback | G18 |
| M01-21 | Coordinated backup and restore verified | G18 |
| M01-22 | Real personal dogfooding accepted by Aris | G23 |

Golden journey: register isolated development checkout → record current blueprint/decisions → bounded work item → Codex architecture → OpenCode implementation using knowledge/native skills → actual Claude consultation and independent review → real human request if relevant → browser detach/reconnect → Codex Anti-Slop → evidence-backed learning → Aris acceptance → later task applies lesson. May use linked bounded work items, and a controlled negative fixture for learning. Do not intentionally break production or fabricate a permission request. A journey cannot replace negative tests or independent verification. All providers required; if essential native capability unavailable, escalate rather than quietly weaken M01.

### M02 Collaborative Engineering HQ (E11–E14)

Separate human accounts, organizations/teams/membership, project-level roles, isolated personal/org workspaces, shared project repositories and work items, assignments/dependencies/Kanban, human DM and project channels, text meetings, evidence-sharing, collective learning, review/decisions/policies/approvals/notifications, actual team observations and operational administration. Preserve M01 capabilities and private conversation boundaries.

M02-01 separate accounts; -02 membership/team; -03 delegated authority/RBAC; -04 personal/org isolation; -05 cross-tenant API/search/graph/artifact/events denied; -06 shared project; -07 human and AI assignment; -08 no lost update; -09 human/human and human/AI communication; -10 real coordination; -11 authorized knowledge/lessons; -12 independent review/approval accountability; -13 revocation effects; -14 scoped policies; -15 authorized native account/subscription policy resolved; -16 measured team workload/security; -17 one additional engineer succeeds; -18 five engineers plus Aris produce actual work. Relevant G16–G19,G21–G23 and inherited gates.

Golden journey: authorized separate accounts → shared project/knowledge → scoped work and concurrent updates → implement/review/resolve blocker → recorded decision/evidence → another engineer uses validated lesson → human acceptance. Rollout V02 before V03. No team account sharing assumed.

### M03 Future Project Management HQ (E15–E18)

Product objectives/discovery/requirements/revisions, initiatives, roadmap/portfolio, backlog, sprint goals/planning/capacity/retro, integrated SDLC, dependencies and work evidence, releases/deployment approvals and actual status, incident tracking and meaningful analytics/insights. One Living Work Item across views; human capacity not AI FTE. Predictive forecasting and advanced autonomy conditional on measured evidence, not mandatory.

M03-01 goals→initiatives/roadmap; -02 requirement revision/acceptance; -03 work traceable to requirement; -04 actual portfolio; -05 sprint planning/goals; -06 human capacity vs AI constraints; -07 SDLC evidence; -08 dependency/blocker; -09 review on current revision; -10 release readiness distinct from Done; -11 actual deploy status; -12 incident/retro improvement; -13 reproducible metrics; -14 freshness/limits; -15 evidence-based recommendations; -16 actual product-to-delivery cycle. Relevant G20–G23 and inherited security/governance gates.

### Universal Definition of Done

Scope and acceptance satisfied; required tests/evidence and independent checks passed; no unresolved blocking findings; truthful todo, current docs and relevant housekeeping; no fake functionality; approved authority; recovery/rollback if relevant; human acceptance where required. Verified ≠ Accepted ≠ Deployed. A release candidate can be approved before pilot, but final milestone acceptance requires actual pilot evidence. Blocked, Not Run, Unknown or Stale are not Pass. Minor suggestions do not block without material impact. No new audit after exit without new material evidence.

## 6. Consolidated blueprint verification crosswalk

MSB §3 remains authoritative; this is an index, not another parallel audit. Reuse one evidence artifact for multiple criteria when exact scope/revision supports them.

| Gate | Evidence focus | Earliest point |
|---|---|---|
| G01 | Actual new-repo baseline | E00 |
| G02 | Rust/backend/IPC/process/PTY feasibility | E01 |
| G03 | Actual SurrealDB SDK/license/integrity/security/search/recovery | E01 |
| G04 | Native permitted subscription route | Before each provider use |
| G05 | Actual native session and supported controls | E03 then E06 |
| G06 | Identity, command safety, managed reservation | First relevant slice, M01 |
| G07 | Lifecycle and honest recovery | E03/E04/E06 |
| G08 | UX truth, preserved design/a11y | E05 |
| G09 | Work/evidence continuity | E03 |
| G10 | Shared current knowledge, humans + at least two agents | E07 |
| G11 | Smart Memory scope/provenance/restore | E08 |
| G12 | Individual learning across sessions | E08 |
| G13 | Anti-Slop, bounded review and false positives | From E00; E10 integrated |
| G14 | Native skill discovery, managed distribution and invocation | E07 |
| G15 | Actual coordination, inbox and cross-check | E09 |
| G16 | Authority, isolation, MCP, secrets, negative tests | Before exposure; expand M02 |
| G17 | Real-time integrity and scoped subscriptions | E02–E05 |
| G18 | Reproducible release, rollback and restore | Before server release |
| G19 | Collaborative isolation and actual shared work | M02 |
| G20 | PM/SDLC actual cycle | M03 |
| G21 | Metrics and learning validity | Progressive |
| G22 | Measured performance/resources | E01 then M01/team |
| G23 | Actual dogfooding | Progressive |

## 7. Workforce & development execution (3.5–3.6)

The 23-area routing table in AHQ-EEH-001 and MSB §2.5C is binding. OpenCode is primary implementation coordinator, not exclusive executor. For complex Rust, Claude Code is primary; Codex handles architecture and Anti-Slop. Independent reviewer must not be the implementer or reuse the same implementation context as independent verification. Human owner decides authority, scope, acceptance, deployment. No automatic fallback or account use. Until product capability exists, manually hand over bounded contracts; do not presume Agent HQ coordinates its own development already.

Every authorized package: context → preflight → truthful todo → implement smallest complete change → relevant deterministic checks/actual integration → risk-based independent review → resolve material findings → consolidate evidence/docs/lessons → report and stop. See handbook for Git authority, native skills, reporting, handover and escalation. No broad “build entire HQ” mandate. First queue E00 → E01 Gate A → E02 → E03/CP02; B/C proofs in parallel when authorized. No E07–E18 implementation in E00. No automatic chaining after package or mandate ends.

## 8. Integration, release and dogfooding (3.7)

| Checkpoint | Proof | Adoption |
|---|---|---|
| CP01 | E00–E01 foundation and decisions; Gate A first, B/C tracked | D00 manual CLI bootstrap |
| CP02 | E02–E03 actual native browser session | D01 small real OpenCode task |
| CP03 | E04–E05 intelligent workspace | D02 concurrent sessions |
| CP04 | E06 all three native providers | D03 native workforce |
| CP05 | E07–E08 knowledge, skills, memory, learning | D04 persistent intelligence |
| CP06 | E09 actual consultation/cross-check | D05 collaborative AI |
| CP07 | E10 personal candidate, authorized pilot and final acceptance | D06 personal integrated use / V01 |
| CP08 | E11–E14 authorized collaborative pilot with one engineer | D07 / V02 |
| CP09 | E11–E14 team validation with five engineers + Aris | D07 / V03, M02 exit |
| CP10 | E15–E18 real product-to-delivery | D08 / V04 |

Validate progressively: V01 personal, V02 +1 engineer, V03 +5 engineers, V04 operational workflow, V05 commercial readiness. V05 requires separate entitlement/licensing/privacy/support/economics decisions. Engineering Preview after CP02 only in authorized secure test scope, not a demo mode. Personal Alpha candidate → independent release verification and Anti-Slop → artifact manifest → explicit target authorization → controlled pilot/deployment → operational evidence → milestone acceptance. Collaborative Alpha then Team Beta follow same process. Integrated Release M03; commercial release separate. No CI mandate or external paid service purchase.

Integration regression: native identity/output/permissions/recovery; authorized DB and IPC; actual MCP and native skills; current knowledge and persistent learning; real inbox/cross-check; Anti-Slop; shared UI state; negative tenant/terminal/security tests; event ordering/replay/backpressure; resource limits; no billing fallback. Re-run affected contract tests and critical gates on revision/environment changes. Do not duplicate audits.

Release manifest: exact source and dirty-tree identity, artifact checksums, frontend/server/executor versions, schema/migration, native provider versions/capability, managed skill versions, configuration names only, checks/evidence, backup/restore, tested rollback, known issues and target authorization. Deploy verified artifact, not untested rebuild. Keep running instance separate from development checkout. Control Plane update should not kill healthy executor; executor upgrade requires drain/checkpoint/reconciliation. DB rollback may lose data; require explicit decision before destructive restore. Source modifications are not automatically rolled back by application release recovery.

Metrics: compare comparable actual tasks before/after; manual context transfer time, decision lookup, session recovery effort, recurrence, human corrections/rework, first-pass acceptance, evidence completeness, coordination overhead, knowledge reuse, cycle time and extra inference billing (target zero). Define numerator/denominator, observation window, scope/model/skill/runtime differences and missing data. No productivity claim based on prompts/tokens/agent activity. Early learning proof is not proof of universal improvement. Performance candidates p95 internal event 100 ms, browser work update/permission visibility 300 ms, message acknowledgment 200 ms, terminal gateway 50 ms, typical scoped API/retrieval 200 ms, reconnect 3 s under defined test conditions; exclude provider inference, declare network and measurement boundaries. RPO/RTO candidates personal 24h/4h, team 1h/1h require validation, not SLA.

## 9. Open decisions and handover

Current repo/Git/art status unknown; Rust feasibility, SurrealDB version/engine/license and all provider compatibility, isolation/auth, runtime entitlement, capacity and deployment target remain open. Team subscriptions/ownership deferred until before team rollout. No estimated duration or purchased infrastructure. No tests have been run in this consolidation. Planning phases are conceptually complete, not product delivery. This file does not modify the original blueprints. Aris authorizes individual mandates; start with E00 only. Escalate material conflicts, don't invent missing details. End of roadmap.
