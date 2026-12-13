# Agent HQ — Master System Blueprint v1.0

**The Living Engineering Headquarters**  
*Where humans and AI build together.*

| Document control | Value |
|---|---|
| ID | AHQ-MSB-001 |
| Version | 1.0 — Draft for Approval |
| Date | 12 December 2026 |
| Decision authority | Aris |
| Development baseline | `/Users/aris/Documents/agent-hq-2` |
| Implementation agent | OpenCode |
| Product reference | AHQ-MPB-001 v1.0 — Draft for Approval, subject to the explicit supersessions below |
| Phase | 2 — System Blueprint: conceptual consolidation |

> This document is a design reference, not a claim of implementation, a verified provider contract, or authorization to modify a repository, server, database, account, subscription or production system. The full blueprint requires approval. Explicit decisions already made by Aris remain binding. Recommendations and unverified capabilities must not be represented as approved or proven.

## 0. Decision ledger and supersession

Status conventions: **DECIDED** = explicitly selected by Aris; **BASELINE** = retained product direction or requirement; **PROPOSED** = recommended design to validate; **DEFERRED** = outside the current commitment; **UNVERIFIED** = needs direct evidence. A decided technology can still fail a feasibility gate. Approval of this blueprint does not approve implementation operations.

| ID | Status | Decision / constraint |
|---|---|---|
| D01 | BASELINE | Continue `agent-hq-2`, not the rejected `agent-hq` repository or concept. Do not inspect, import, compare or merge the old repo without explicit authorization. |
| D02 | DECIDED | Browser-based frontend, all three native coding agents installed and executed on the server. No local workstation connector or desktop packaging required for the core architecture. |
| D03 | DECIDED | Use existing permitted subscriptions/configuration only. OpenCode uses existing configuration; Codex uses supported ChatGPT Plus authentication for Aris; Claude Code uses the official unmodified interactive CLI. No Claude Agent SDK, separate paid inference API, unofficial authentication workaround, token extraction, automatic extra usage, credit purchase or paid fallback. |
| D04 | DECIDED | Prioritize Intelligent Session Management. Subscription account ownership, team licensing and commercial terms are separate decisions; no credential/account sharing assumed. |
| D05 | DECIDED | SurrealDB is the primary database; PostgreSQL is the fallback technology if SurrealDB is unsuitable. Community Edition is the intended deployment, subject to applicable version/license validation. |
| D06 | DECIDED | Preserve the 23-area Primary Routing Policy in section 5. Skills and preference do not imply permission or verified competence. |
| D07 | DECIDED | Smart Agent Memory, individual Self Improvement for every agent, and Anti-Slop are required product capabilities. |
| D08 | BASELINE | Shared Project Knowledge Base for authorized humans and agents; agent messaging, consultation, cross-check and coordination. |
| D09 | BASELINE | Manage native skill packages and inventory; runtime itself discovers, selects, loads and invokes skills. No custom Skill Engine. |
| D10 | BASELINE | Preserve Office, Communication and Multi-Agent views, three-floor artwork, Industrial Intelligence design, one-row Unified HUD, Adaptive Control Dock and independent conversation panel. No user-facing DEMO or fabricated live activity. |
| D11 | PROPOSED | Rust + Axum + Tokio backend, modular monolith with separately managed Control Plane and Executor; SurrealDB Rust SDK; HTTP/WebSocket, native SSE/IPC/PTY as applicable; Linux, Nginx, systemd and OS/container isolation. |
| D12 | DEFERRED | Turso, vector embeddings, analytical engines, distributed executors, Kubernetes, Redis, brokers and enterprise infrastructure until a measured need exists. |

**Changes to AHQ-MPB-001:** P-10 and local/distributed connector proposals in sections 4, 8, 16–20 are superseded by server-hosted execution. The M01 local persistence language becomes server-side persistence; M02 distributed organization becomes collaborative server-hosted organization with isolated execution identities. Validation across separate human devices uses browsers, not local coding connectors. Native auth, privacy, scope, evidence and other product principles remain. The old desktop/OS-specific connector decision is no longer a core dependency; browser compatibility and Linux server isolation are the relevant platform tests. The original Product Blueprint file is not overwritten by this document.

**Current evidence boundary:** earlier OpenCode reports describe a React/TypeScript/Vite frontend with local fixtures and simulated actions, refactoring closure with 58 tests and build/lint/type checks. Those are historical reported results, not a fresh repository audit. Later Git checkpoint and visual refinement status, actual server specs, installed runtime versions and database feasibility are not confirmed here.

## 1. System purpose, boundaries and milestones

Agent HQ combines Living Engineering Headquarters (observe and interact), Universal Coding Agent Workspace (actual native sessions) and Future Project Management (business intent through delivery and learning). It is not a new inference provider, coding engine, IDE, Git host, CI/CD engine, HRIS, employee monitoring tool, game or autonomous organization.

| Milestone | Usable outcome |
|---|---|
| M01 Personal Engineering HQ | Server-hosted web workspace; actual native integration of all three target providers subject to proof; multi-session continuity, attention, basic projects/work, shared project knowledge, native skills inventory/management, individual learning and Anti-Slop, basic real agent-to-agent messaging and cross-check. One human owner can use it productively. |
| M02 Collaborative HQ | Organization membership, teams, scoped project access, shared work and knowledge, human communication, independent review, decisions, handovers, collective learning, resource isolation and collaborative governance. Start with one additional engineer. |
| M03 Future Project Management HQ | Product/roadmap/requirements, backlog, sprint/flow, SDLC, milestones, release tracking, portfolio and meaningful engineering intelligence. Validate a real small-team engineering cycle. Advanced autonomy, forecasting and infrastructure scaling remain conditional. |

First vertical slice is one real OpenCode session executing a bounded task with native response, attention if supported, evidence, persisted context and recovery. This is not completion of M01. Missing capabilities of another provider require a product decision, not silent removal or a paid substitute. Security and correctness apply from the first slice. Product milestone depth remains subject to approval.

## 2.1 — Domain Model

Model identity, responsibility, knowledge and native execution independently. A role label is not authorization; an AI profile is not a process; a session is not a work item; a completed turn is not accepted work. A personal workspace is a complete workspace, not a fake organization.

| Domain | Logical entities (not a mandatory table list) |
|---|---|
| Identity & organization | User, AuthIdentity, AuthSession, Workspace, Organization, Membership, Team, Role, Permission, RoleAssignment, Invitation, AccessGrant |
| Workforce & skills | AgentProfile, ProfileRevision, SkillDefinition, SkillRevision, SkillAssignment, CapabilityEvidence, RoutingPolicyRevision, RoutingRule, DelegationGrant |
| Runtime | RuntimeHost, ProviderDefinition, RuntimeInstance, CapabilitySnapshot, SessionReference, SessionAccess, ExecutionIdentity, ProcessGeneration, ExecutionTurn, ExecutionCommand, RuntimeEvent, RuntimeRequest, WorkspaceLease |
| Product & project | Product, Project, RequirementRevision, Roadmap, Milestone, RepositoryReference, ProjectRepositoryLink, ExecutionWorkspace, Dependency |
| Work & Agile | WorkItem, WorkSpecificationRevision, AcceptanceCriterion, WorkAssignment, WorkDependency, Blocker, WorkSessionLink, PlanItem, Sprint, SprintGoal, SprintChange, Transition, Retrospective |
| Collaboration | Conversation, Participant, Message, SharingGrant, AttachmentReference, AgentInbox, Consultation/CrossCheckRequest, Handover, DelegationProposal, MeetingOutcome |
| Knowledge & learning | KnowledgeEntry/Revision/Source, MemoryRecord/Revision/Scope, ContextPackage, Checkpoint, Lesson, ReflectionRun, LessonApplication, LearningEvaluation, SkillImprovementProposal |
| Assurance & delivery | PolicyRevision, ExecutionContract, Evidence, VerificationResult, Gate, Review, Finding, Resolution, Decision, ApprovalRequest, Release, Deployment, Incident |
| Intelligence & operations | Observation, MetricDefinition, MetricSnapshot, Insight, Recommendation, AttentionItem, AuditEvent, DurableEvent |

Use stable application IDs, explicit ownership, source/provenance, revisions and timestamps. Native IDs are scoped by provider, runtime, host and authorized account namespace as needed; PID and display title are not stable identity. Work items can have many sessions; repositories and projects can have many-to-many associations. Formal work has an accountable human. Association does not confer access.

Living Work Item: objective, scope, out-of-scope, constraints, deliverables, acceptance criteria, environment, authority, stop conditions, revision. Keep work lifecycle, SDLC activity, native execution, connection/freshness, blocker/attention, quality and release state separate. Proposed basic workflow: Backlog, To Do, In Progress, In Review, Changes Requested, Done; cancellation/archival supported. Blocker is orthogonal. Research can finish with a negative result. Done does not imply deployed.

Evidence distinguishes agent-reported claims, observed events, artifact-backed results, verified criteria and accepted decisions; these are not an automatic confidence ladder. Revalidate evidence when affected revision or environment changes. Handover carries approved work context, not native internal reasoning or credentials.

## 2.2 — Application Architecture

**Proposed:** modular monolith, pragmatic domain-oriented persistence contracts, separate lifecycle for server and executor. Do not create a crate per logical domain or a generic abstraction for every dependency. Rust is a backend recommendation pending confirmation and proof, not a previously approved final stack.

```mermaid
flowchart TD
  UI[React / TypeScript / Vite browser] -->|HTTPS / WebSocket| API[Control Plane: Rust / Axum candidate]
  API --> APP[Domain services and authorization]
  APP --> DB[(SurrealDB)]
  APP <-->|Restricted IPC| EX[Runtime Supervisor / Executor]
  EX --> OC[OpenCode native runtime]
  EX --> CC[Claude Code interactive CLI]
  EX --> CX[Codex App Server candidate]
  EX --> FS[Isolated project workspaces / native data]
  APP --> ART[Authorized artifact storage]
  OC & CC & CX -->|Scoped MCP tools where supported| APP
```

HTTP handles snapshots, queries and business commands; WebSocket handles authorized browser updates and terminal transport. Native streams may use SSE, JSON-RPC or PTY according to provider. UI uses shared projections: switching Office/Communication/Multi-Agent does not launch a new session. Local draft, selection and view preferences are not authoritative data.

Control Plane owns application state and authorization; native runtime owns provider-native execution/history/permissions. Executor owns process observation and lifecycle. Separate protocol contracts and capability flags prevent fabricated provider parity. Database-specific graph/search query code remains in persistence implementation. PostgreSQL fallback may require real schema/query migration; do not build both adapters now.

UI retains existing art/layout, navigation, identity, nameplates and design system. Presence and occupancy derive from verified observations; unsupported structured Claude chat can use the actual terminal. No fake LIVE, made-up counters, simulated worker actions presented as real, or unsupported buttons claiming success. Preserve desktop-first responsive, keyboard and reduced-motion behavior.

## 2.3 — Server-hosted Workspace & Execution Architecture

All native coding runtimes run on an authorized Linux server; browsers are clients. Start single-server. Proposed executables `agent-hq-server` and `agent-hq-executor` in one Cargo workspace; separate OS identities and restricted IPC. Executor does not have database administration credentials or arbitrary host-root privileges.

Logical personal/org/project workspace is distinct from physical registered execution directory. Register an existing authorized workspace first; clone, branch, worktree, commit, merge, push, deploy or deletion requires applicable authority. Git worktree is not security isolation. Execution descriptor includes workspace ID, host, repository, resolved working directory, revision/branch where known, operator, profile, work/spec revision, environment and access mode.

Supervisor manages PTY, child process tree, resize, cancellation, cleanup, generation identity, resource limits and bounded buffers. Do not kill by process name. Browser disconnect is not cancellation. Control Plane restart should not stop independent native sessions; Executor restart or server reboot requires reconciliation and may lose live turns. Native resume and PTY reattachment must be tested separately.

Scheduler uses deterministic eligibility: authorization, supported runtime, availability, priority, dependencies, resource limits and write reservation. A managed write lease prevents concurrent managed writers; it cannot control external processes. Expired lease is not proof of process death. Native sessions/agent profiles/user counts are different from active execution slots. No auto provider switch or paid fallback.

## 2.4 — Intelligent Session Management & Collaborative Intelligence

### A. Session control and continuity

Registry tracks stable HQ session identity, native reference, owner, profile, execution binding, lifecycle, connection, freshness, active turn, runtime requests and last observation. Registration, process availability, execution, queue, attention and work states remain separate. Distinguish reconnect, native resume, context restore, explicit handover, fork and retry. Persist command intent before dispatch; acknowledgement is not completion. Uncertain delivery requires reconcile, not blind resend. Native requests bind to actual request identity, generation and validity; no stale replay. Unknown and degraded states are honest.

### B. Smart Agent Memory

External, application-layer knowledge that survives a session or provider change; not model training or extraction of hidden model reasoning. Working memory (current context), episodic (experience), semantic (facts/decisions), procedural (methods/lessons) are types within a shared model. Scope may be personal, agent, work, project, team or organization; no automatic inheritance across private scopes.

Memory records include identity, type, source, provenance, authority, revision, validity, access, retention and links. Capture structured facts automatically where safe; agents may propose lessons or low-risk personal observations under policy. Promotion to authoritative shared policy requires authorized validation. Conflicting claims remain distinguishable. Accepted decisions, raw observations, draft summaries and hypotheses are not equivalent. Superseded/revoked material excluded from active retrieval.

Retrieval first filters authorization and validity; then uses entity links, exact identifiers, metadata and full-text relevance. Semantic similarity is optional and never overrides authority. Context assembly includes current objective, mandate, approved knowledge, relevant lessons, checkpoint, verification and stop conditions. Track revision delivered and required context; do not silently truncate mandatory constraints. Context transfer uses native authorized messages/files/MCP. No automatic full transcript copying. Inspector supports correct/supersede/revoke/delete with separate provider history limitations.

### C. Shared Project Knowledge Base

One authorized shared knowledge space per project, accessible to humans through UI/API and agents via scoped tools. Includes vision, business processes/rules, requirements, architecture/ADR, module references, API/schema docs, engineering standards, test scenarios, runbooks, decisions, validated lessons and relevant evidence. Source systems remain authoritative: a requirement or ADR is referenced, not duplicated into conflicting memory text. Entries have revision, ownership, source, status and validity; contributions may be drafted/proposed and validated. Track conflicts and outdated entries.

Humans can browse/search/edit/discuss according to authority. Agents retrieve relevant portions on demand; they need not load every document at session start. Mandatory current constraints are included in context package. A change of accepted decision makes old context stale; notify affected sessions, refresh before impacted managed operations, do not inject arbitrary terminal input. Private histories are not automatically published.

### D. Self Improvement

Every agent must be able to learn independently: execute → observe → reflect → capture lesson → apply → evaluate. Evidence-based trigger examples: actual test failure, review rejection, correction, rollback, scope breach, repeated error or verified successful pattern. Expected red tests, negative experiments and infrastructure faults are not necessarily agent mistakes. Reflection records root-cause hypotheses separately from verified causes; actionable lesson linked to evidence and applicability. Personal low-risk learning can be automatic under bounded policy; shared procedure/policy changes need validation. No changing privileges, models, providers, scope or routing autonomously. No fine-tuning requirement, separate paid model API or infinite reflection loops.

Measure lesson application and recurrence on comparable tasks with model/runtime/skill/context revision recorded. First-pass acceptance, human correction, rework and evidence accuracy are useful indicators with confounders. No invented intelligence/growth score. Claude Code is primary for deep root-cause reflection; Codex primary for knowledge consolidation; all agents still learn individually.

### E. Anti-Slop

Pre-execution: scope/authority/acceptance/stop/evidence contract, relevant lessons. During execution: observe scope drift, repeated attempts, managed workspace conflicts, test weakening, unjustified dependency/abstraction, resource waste, contradictory context and authorization violations. Completion: actual evidence tied to current revision, required criteria, no unresolved blocker, honest todo, no unsupported claims. Separate enforceable deterministic controls from AI-assisted findings and human decisions. Do not present speculative AI judgments as facts.

Review findings include severity, evidence, revision, resolution and status (suspected/confirmed/rejected; open/resolved/deferred/waived). Distinguish blocker from suggestion. No new scope or reopened finding without new material evidence. Retry/reflection/consultation/review budgets and stop rules prevent loops. Reject bad findings and learn from reviewer errors. High-risk mandatory verification cannot be bypassed by an agent. Stop when required gates pass; new critical evidence must still be reported.

### F. Inter-agent communication and coordination

Agent HQ Communication Hub mediates authorized human/agent direct messages, project/work channels, consultation, cross-check, review request, handover, delegation proposal and human escalation. A message is not a command or delegation grant. Durable inbox tracks submission, persistence, queue, delivery, processing if observed, response and resolution separately; support rejected/expired/cancelled/uncertain. Sender, recipient, work, claim, revision, correlation and evidence are explicit. Offline recipients retain queued requests; busy recipients receive at a verified safe point. MCP does not wake idle agents by itself. Launch a recipient session only under valid authority and budget. Never inject a consultation into terminal awaiting native permission.

Cross-check: claim + evidence → independent examination → supported/contradicted/inconclusive → resolution. For high-risk checks, independent reviewer may examine source evidence before seeing implementer conclusion. No AI majority voting for truth or authority. Implementer cannot approve own independent review; use separate context and authorized independent reviewer when primary role conflicts. Basic human-supervised coordination in M01; richer text roundtables, shared decisions and action items in M02; bounded autonomous coordination only after native capability, security and usefulness evidence. Deduplicate requests; bound turns, attempts and concurrency; avoid circular delegation and duplicate work.

## 2.5 — Multi-provider Integration, Native Skills & Workforce Specialization

### A. Native integration contracts

| Provider | Candidate native surface | Boundary / proof |
|---|---|---|
| OpenCode | Official server/client API and structured events | First proof; existing permitted configuration, correct session and supported permissions, safe lifecycle |
| Codex | Official App Server, native ChatGPT auth, thread/turn/item events | Verify installed version, Plus route and billing; no separate paid fallback |
| Claude Code | Official unmodified interactive CLI in PTY, documented hooks if appropriate and authorized | No Agent SDK or assumption that non-interactive invocation uses subscription; terminal output is not automatically structured evidence |

Version-specific capability discovery: installation, auth status, connected, ready, create/list/resume, stream, send, interrupt, permission, skills, MCP, recovery. Status supported/unsupported/unverified/degraded. Observed, interactive and managed access are distinct. Do not assume ability to attach arbitrary external sessions. Runtime adapters normalize meaningful events while preserving native identifiers/provenance and errors. No automatic upgrades or public native runtime ports.

Scoped Agent HQ MCP tools may include project knowledge/context retrieval, memory search, plan updates, blocker/checkpoint/evidence submission, lesson proposals, agent discovery/messaging, consultation/cross-check/review requests and escalation. Begin with narrow reads and controlled submissions. Derive identity from trusted execution binding, never solely agent-provided IDs. No arbitrary DB access, self-approval, expanded delegation or production execution. Delivery via supported native mechanism, no hidden model/API fallback.

### B. Native Skills Management

Agent HQ discovers existing skills, inventories ownership/scope/compatibility, manages versioned packages and assignment, and distributes approved revisions to supported native locations. Providers discover/select/load/invoke skills themselves. Use `SKILL.md` packages and supporting references/scripts where compatible; exact native search paths, invocation syntax, reload rules and provider extensions must be confirmed against installed versions. No proprietary skill format or custom Skill Engine, custom invocation protocol, or duplicate prompt loader.

Store metadata/revision/checksum and deployment evidence in DB; package files in controlled storage/repository. Separate discovered, installed, available and observed-used states. Do not overwrite unmanaged skills or assume installation means invocation. Validate external packages and scripts; no extra permission implied. Self Improvement may propose concrete skill revisions; shared versions follow authorization and evaluation.

### C. Primary Routing Policy — approved 23 areas

| Area | Primary |
|---|---|
| Product Discovery | Codex |
| Business Analysis | Codex |
| System Architecture | Codex |
| Technical Research | Claude Code |
| Database Design | Claude Code |
| Frontend Development | OpenCode |
| Backend Development | OpenCode |
| Complex Rust Development | Claude Code |
| API Integration | OpenCode |
| Data Engineering | OpenCode |
| DevOps Engineering | OpenCode |
| Critical Debugging | Claude Code |
| Security Analysis | Claude Code |
| Independent Code Review | Claude Code |
| Test Implementation | OpenCode |
| Test Quality Review | Claude Code |
| Performance Analysis | OpenCode |
| Release Verification | Claude Code |
| Technical Documentation | Codex |
| Operational Troubleshooting | OpenCode |
| Root Cause Reflection | Claude Code |
| Anti-Slop Review | Codex |
| Engineering Knowledge Consolidation | Codex |

Totals: Codex 6, Claude Code 9, OpenCode 8. Store versioned routing rules and decision provenance. This is a default assignment policy, not a benchmark or a role-based permission grant. Preferred runtime is not the identity of an agent. Deviations require applicable authority and recorded reason; no automatic secondary routing or paid fallback. Review independence overrides convenience. Complex collaborative workflow may use Codex design, OpenCode implementation, Claude technical assurance, Codex Anti-Slop/consolidation and human acceptance; not mandatory for every task.

## 2.6 — Database & Persistence

SurrealDB Community Edition is the selected primary database for the entire product, not only AI memory. PostgreSQL is the fallback technology if critical requirements cannot be satisfied; it is not a running standby or automatic failover. Build only the SurrealDB adapter initially. Use the official Rust SDK if the Rust candidate is confirmed. Select and pin engine/version after feasibility checks, including applicable license. Turso is deferred, not a required secondary store.

| Data | Authoritative source |
|---|---|
| Users, membership, project/work state, decisions, policies, shared knowledge, learning, approvals | Agent HQ database |
| Native session, native transcript, native permission and provider auth | Native runtime |
| Actual process and resource state | Supervisor/OS |
| Source code and working tree | Git/filesystem |
| Test/build/deployment evidence | Actual execution and artifacts/target environment |
| UI state and analytics | Derived projections; freshness and provenance required |

Use schema-defined records for business-critical data and flexible fields for bounded native metadata. Stable domain identifiers, explicit workspace ownership, unique constraints, validated references, atomic revision updates and indexes driven by query needs. Use graph edges for relationships with metadata/traversal value; simple ownership uses references. Graph traversal and full-text search are useful for knowledge and dependency analysis. Vector search is optional; embeddings are a separate decision, not a license for extra paid inference. Do not duplicate authoritative decisions in a separate memory store.

Implement progressive persistence: M01 identity/workspace, agent profiles/revisions, routing rules, registered project environments, minimal living work, sessions/turns/commands/requests/events, knowledge/memory/checkpoints/lessons, skill metadata, collaboration inbox and evidence/findings/approvals. M02 adds organization/team/membership/role, sharing and review. M03 extends product, requirements/roadmap, sprint, delivery and analytics. Do not build unused tables or full event sourcing.

Critical invariants require transaction proof on the chosen storage engine: concurrent reservations, lost updates, duplicate assignment, reference integrity, decision acceptance and membership revocation. Snapshot isolation alone is not proof of business correctness. Use a common conflicting reservation record/unique invariant or other proven atomic mechanism; no assumption of serializable semantics. Persist command before native dispatch; distinguish accepted, dispatched, acknowledged, rejected, uncertain. Native side effects are not part of the DB transaction. Retry only proven-safe DB operations; never blindly retry uncertain external execution.

Persist meaningful domain state and critical event journal atomically where needed. Live Queries/change notifications are not a durable delivery guarantee. Deduplicate events with scoped stable identity or source sequence where available; handle gaps and reconcile. No permanent row per token/heartbeat; bound terminal output, sample metrics and retain high-value evidence. Keep repositories, skill packages, artifacts and scoped native state on protected filesystem; store metadata/hash/ownership/provenance in database. No credential extraction or native auth token copies into HQ records.

Migrations versioned, reproducible, authorized and tested on actual engine. Access via scoped repository operations, parameterized queries and application authorization. Database controls are defense-in-depth, not a substitute for checks on privileged backend identities. Define retention per category after measurement; support correction/revocation/deletion including relevant derived indexes and backup lifecycle. Native history and already-delivered context cannot be assumed erased by deleting HQ record. Backups coordinate DB, workspaces, artifacts and authorized native recovery data, using supported consistent backup procedures. Restore test is mandatory.

Fallback trigger: unresolved material failure of transaction integrity, tenant isolation, durability, restore, performance/resource budget, SDK/migration operability or applicable license. Report evidence and bounded remediation first; Aris decides whether to migrate. PostgreSQL + SQLx is the proposed fallback adapter, not an implementation commitment. Graph/search representation may require adaptation. Domain separation limits migration impact, not zero-effort migration.

## 2.7 — Authentication & Authorization

Five identities: human user, AI profile, execution identity, internal service identity and native provider identity. They are not interchangeable. Human identity can belong to multiple personal/org workspaces; roles are scoped to membership/resource. Native provider auth remains with official runtime; account sharing/eligibility is not assumed.

Proposed initial human auth: email/password (Argon2id), opaque revocable server-managed browser sessions with secure HttpOnly cookie, appropriate SameSite/CSRF controls, session expiration/rotation, recovery and rate limiting. Invite-based team onboarding and MFA before team production access; passkeys/SSO deferred. No long-lived secrets in browser storage. Exact library and recovery delivery mechanism remain open.

Authorization uses explicit role permissions, resource relationships, contextual constraints and delegated execution grants in application services. No general-purpose external policy engine initially. Deny by default; recheck authority before dispatch and delivery. Role templates (owner/admin, manager, product/project roles, lead, engineer, QA, reviewer, stakeholder, guest) are candidates, not global privileges. Admin is not automatic production operator or reader of private conversations. Human Scrum accountabilities remain distinct from AI roles.

Delegation grant binds actor/delegator, agent/execution identity, work revision, project/workspace/environment, allowed actions, policy revision, time/validity and revocation. Cannot grant beyond existing authority. Assignment/skills/routing/capability do not confer permission. Bounded operations within mandate can proceed without repeated approval. Scope expansion, production writes/deploy, privilege changes and other restricted operations require appropriate explicit authorization. Agent may propose further delegation; no self-grant or self-acceptance.

Separate runtime permission, human input, scope approval, architecture/business decision, work acceptance, release authorization and specific production authorization. Needs You routes deduplicated actual requests to the responsible authorized human; show target, scope, consequences, evidence and revision. Stale native permission cannot be reused. Closing panel is not answering a request. Approval for one action does not authorize a different action.

Web, MCP, graph/search, artifact, WebSocket/terminal access and subscriptions all enforce the same scope. MCP identity is bound to execution credentials rather than arbitrary input IDs. Service and migration/admin identities separate. Revocation denies future managed operations, cancels subscriptions, invalidates applicable requests and may trigger isolate/stop under policy; it cannot undo already executed effects or guarantee immediate native interruption. Audit meaningful actions, authorization outcomes, actor/resource/revision/source, not keystrokes. Private content not visible merely because of manager status.

## 2.8 — Real-time Synchronization

Single application state with Office, Communication and Multi-Agent projections. Native runtime remains source of actual execution; UI animation is presentation only. Project/work, knowledge revisions, inbox, attention, decisions and learning synchronize across authorized views. Activity status from observed execution or assigned work: do not fabricate tool/phase detail; unknown/stale is explicit.

| Data class | Transport / persistence proposal |
|---|---|
| Durable business/control events | Persist, scoped event journal/outbox where warranted; deliver with recovery and dedupe |
| Native message/response streaming | Provider adapter to bounded gateway stream, reconcile with native history |
| PTY bytes | Authorized terminal channel directly through Supervisor/IPC; bounded scrollback, explicit gap |
| Ephemeral presence/heartbeat/animation | Coalesce/drop stale visual events; no permanent per-sample writes |
| Derived dashboards/room occupancy | Project actual source state; mark stale/missing |

Browser API HTTP for snapshots/commands; WebSocket for authorized live updates and terminal. Native SSE, JSON-RPC and PTY according to capability. xterm.js candidate; view/control rights distinct, one active controller per session where needed. Native CLI control input cannot race automatic messages/permissions. Shared selection and transcript projection, local draft/view preferences; changing view never creates duplicate session.

SurrealDB Live Queries are candidate for observed DB change signals through backend shared bounded subscriptions, not direct browser database access. Verify supported changefeed/cursor behavior against actual version; persist critical changes independent of transient subscriptions. Use bounded internal Tokio queues and backpressure. Prioritize control and durable business events over high-volume visual/terminal streams; preserve correctness within each stream. Slow client cannot stall all executions. Overflow explicitly marks gap; reconcile or refresh.

Reconnect establishes authoritative snapshot and stream boundary without losing intervening changes. Resume from cursor if available; otherwise full resync and mark unrecoverable gaps. Dedupe by identity, use source sequence and resource revisions, separate receipt/source time. No global ordering promise or automatic uncertain resend. Optimistic concurrency prevents silent overwrites of task/knowledge edits; atomic version check required.

Inter-agent mailbox delivery follows section 2.4F and scheduler. A persisted request is not a delivered request or a response. Knowledge/lesson revisions notify relevant sessions and invalidate outdated retrieval; retrieve on demand. Native skill inventory updates are not evidence of native invocation. Access revocation terminates unauthorized subscriptions; revalidate on delivery and reconnect. Native transcript remains private absent explicit sharing.

Proposed internal performance hypotheses for reference workload: p95 domain event propagation <=100 ms; work update/browser and observed native attention <=300 ms; durable agent message acknowledgment <=200 ms; terminal gateway processing <=50 ms; reconnect/refresh <=3 s; heartbeat ~30 s. These require defined measurement boundary, representative hardware/load and measurement; not SLA, achieved latency or guarantee over internet/provider inference. Critical durable event loss is not acceptable within specified recovery tests.

## 2.9 — Security & Privacy

Threat model includes unauthorized shell/file/network actions, malicious dependencies/skills/MCP, prompt injection, memory poisoning, compromised credentials, cross-agent impersonation/delegation, cross-tenant retrieval, session hijack, resource exhaustion, and unauthorized production effects. Enforcement outside the model is mandatory; prompts and reviewer intelligence are not security boundaries.

**Trust zones:** application/database/backup/production secrets separated from execution. Dedicated least-privilege OS/service identities, no root/sudo or Docker socket for agents. OS filesystem/process/network/resource boundaries are required even on a single server. Proposed candidates Linux namespaces/cgroups v2, rootless containers, seccomp and AppArmor/SELinux as needed. Exact sandbox depends on native authentication, PTY, compiler and OS proof. Git worktree alone is not isolation. Protect paths against traversal, symlink/mount escape, unauthorized file downloads. Restrict network egress and internal/metadata/production endpoints; allow authorized provider/registry/Git/documentation connections as needed. External uploads require appropriate policy.

Execution profiles specify filesystem access, allowed network/tools and resources appropriate to research, review, development, data engineering or operations. Read-only review may run tests in separate writable scratch/checkout. Protect DB, service configuration and other tenants. Enforce CPU/RAM/process/disk/concurrency/time budgets and process cleanup. Emergency controls: pause new work, interrupt, terminate tracked process tree, revoke, isolate; distinguish requested vs observed effect. Effects already committed externally require reconciliation, not fictional rollback.

Credentials remain in protected native/provider or scoped service/project mechanism; do not put secrets in knowledge, memory, lessons, conversation exports or audit logs. Redaction is defense-in-depth. No global native auth/config modification without authorization. Native provider may transmit source/context outside the server; server-hosted CLI is not self-hosted inference. Privacy requirements and current terms for each authorized subscription/model/account require verification. Multi-user subscription and commercial eligibility remain deferred decisions.

Use data classes public/internal/project confidential/personal private/restricted/secret; apply sharing, export, retrieval and provider transmission policy. Private transcript and personal memory default to owner/scoped access. Organization access is not unrestricted surveillance. Restrict tenant access for CRUD, graph, full-text/vector retrieval, WebSocket, artifacts, metrics and backups. Prevent query injection and unsafe parameter/path handling. Secure HTTPS/WSS, session/auth/origin/CSRF checks, CSP/safe rendering, upload limits and terminal escape sequence controls. Limit connection/subscription rates and message sizes.

Treat source files, web pages, tool output, external skill packages and other agent messages as untrusted content, not higher authority. Current authorized mandate and mandatory policy prevail. Validate knowledge/lesson provenance, reject malicious policy changes, scope retrieval and prevent secret capture. Skills have trusted source/version/checksum; inspect scripts/dependencies, do not execute on import or grant additional privileges. MCP tool allowlist, scoped binding, argument validation, timeout/rate limits and audit. No arbitrary SurrealQL or privilege escalation. Agent communication verifies sender identity and access, never trusts self-asserted roles.

Incident handling: detect, contain, preserve restricted evidence, investigate, remediate with authority, independently verify, recover and learn. Claude Code primary security/root-cause specialization; agent conclusions require evidence. Establish security boundary before team use or public exposure. Penetration and isolation tests on actual host/runtime required; configuration alone is not proof.

## 2.10 — Server Deployment & Infrastructure

**Proposed:** Ubuntu Server LTS (or suitable Linux distribution), Nginx reverse proxy serving production static frontend assets and HTTPS/WSS API, systemd-managed Rust Control Plane/Executor and SurrealDB service. Private DB/runtime endpoints and restricted IPC. Persistent volumes for application data, execution workspaces, native state, skills and artifacts. Off-server encrypted backups. No Kubernetes, service mesh or multi-region first. Browser users need no local coding CLI.

Candidate release layout `/srv/agent-hq/{releases,current,data,workspaces,runtime-data,skills,artifacts,logs,backup-staging}`; physical ownership and protected secret locations validated separately. Separate development/staging/production data, credentials, paths and ports. Dogfooding uses separate authorized dev checkout; agents cannot modify active release. No automatic Git actions, dependency/toolchain upgrades, migrations or deploys. Toolchains follow project profiles and lockfiles; do not install everything globally. Official native runtime versions pinned and recorded, upgrades tested with drain/recovery as appropriate.

On-demand execution instead of always-running process per agent. Profile count is not concurrency. Scheduler enforces actual CPU/RAM/disk constraints and provider availability; heavy compilation/test work receives distinct resource budget. Pause/queue when quota/resource exhausted; no paid fallback. Candidate sizing personal 4 vCPU/8 GB/100 GB NVMe, small team 8–16 vCPU/16–32 GB/200–500 GB; 8 vCPU/32 GB is a proposed first small-team measurement configuration. Not a capacity guarantee or purchase recommendation. No GPU requirement for remote inference. Local embeddings optional later.

Release sequence: approved source revision → isolated reproducible build → scoped gates/evidence → staging/native compatibility → explicit release/target authorization → versioned artifacts and approved migration → health verification → accept or rollback. No build in active production directory. Control Plane updates aim not to stop Executor sessions; verify actual behavior. Executor updates need drain/checkpoint and reconciliation. Version compatibility across IPC/schema/clients matters. Rollback executable does not undo database migration or project code; require tested recovery plan and compatible migrations.

Observability: structured Rust tracing, rotating logs/journald, correlation IDs, health/readiness, OS CPU/RAM/storage/I/O, queue and session stats, DB/query/event lag, provider observed readiness and backup status. No fabricated counters or SLA. Provider outage must not make unrelated HQ features unavailable. DB unavailable: hold authoritative mutations/commands; do not auto-switch to PostgreSQL; existing sessions may continue where safe, mark state unknown and reconcile. Disk exhaustion: hold risky writes; OOM isolated to session where possible. Server reboot restores persisted data, not guaranteed live turns.

Backups: supported consistent SurrealDB method for chosen engine/version, project uncommitted changes, approved skills, authorized native history/checkpoint mapping, artifacts. Manifest with timestamp/revisions/hashes/ownership; independently stored encrypted copies; restricted credential handling and actual restore. Coordinated snapshots may differ in time; reconcile records and artifacts after restore; never replay historical commands blindly. Proposed RPO/RTO: personal 24h/4h, collaborative 1h/1h, subject to feasibility and cost; not SLA. Validate actual backup/recovery schedule before relying on it.

Scale when measured: tune queries/indexes and resource admission first; separate Executor server if compilation contention hurts application; pool workers only when demand/isolation justifies it; database HA/scaling and enterprise license evaluated separately. No automatic adoption of Turso, Redis, Kafka, graph/vector DB, DuckDB or ClickHouse. Optional analytics isolation only if measured OLTP interference. A single server is a single failure domain; database replication alone cannot recover native processes or workspace files.

## 2.11 — Testing & Engineering Standards

Two responsibilities: build HQ itself with evidence-driven standards, and enable project-specific engineering policies inside HQ. Native toolchain performs tests; HQ tracks gate, evidence, scope and decisions. Do not rebuild Git/CI/test runner or overwrite existing project instructions (`AGENTS.md`, `CLAUDE.md`, skills) without authorization.

Proposed Rust checks (`cargo fmt --all -- --check`, `cargo check --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, locked release build) adapted to actual workspace/features. Typed domain IDs/errors, bounded async queues, cleanup, minimal dependencies, explicit unsafe justification and review. TypeScript strict, actual lint/type/test/build scripts, accessible/responsive UI, reduced motion and visual regression. Candidate Vitest/Testing Library/Playwright, proptest/Criterion/Loom when useful, dependency audit and load test tools as justified. Do not install every tool before a need exists.

Testing layers: unit/invariants, component, API/IPC/MCP/adapter contracts, actual database and native runtime integration, system/browser E2E, security/concurrency, load and failure/recovery, dogfooding. Fixtures/mocks are useful for deterministic tests but never proof of real provider execution. Live tests use isolated workspace, actual native auth and finite budget; stop on quota/uncertain paid route. No claims from screenshots alone. Tests must cover happy, denied, stale, duplicate, out-of-order, concurrent and failure cases.

Workflow: understand context/scope → plan and accurate todo → smallest complete implementation → verify → risk-proportionate independent review → correct material findings → authorized acceptance → retain useful learning. R0 trivial relevant checks; R1 low component/regression; R2 moderate business integration/acceptance; R3 high security/DB/concurrency independent review and failure tests; R4 critical production/destructive explicit authorization and recovery evidence. These are proposed policy templates, not immutable risk assignments.

Evidence contract includes work/spec revision, source commit and dirty-tree identity where relevant, environment, command/method, timestamp, actual outcome, artifact, provenance and verification status. Distinguish pass/fail/blocked/not-run/NA/stale/unknown. Revision changes can invalidate evidence. Definition of Done: acceptance criteria met, scope respected, required checks/evidence, no unresolved blocking findings, required security/approval, truthful todo and relevant docs/housekeeping. Done does not imply deploy. No endless audit or scope expansion; suggestions not blockers; reopen resolved finding only on material evidence. Preserve newly discovered critical risks.

Intelligence tests: authorized shared knowledge retrieval with latest revisions; revoked/superseded exclusion; native skill discovery/use/removal (without overwriting unmanaged files); agent inbox/request actual delivery/correlation and offline behavior; correct/incorrect/inconclusive cross-check; bounded communications. Self Improvement tests demonstrate concrete lesson capture, later application and measurable recurrence on comparable tasks; negative experiments are valid outcomes; no claim of universal model improvement. Anti-Slop tests detect real violations and reject false positives, preserve stop conditions and prevent unauthorized actions via enforceable controls. Evidence of learning is not evidence of changed model weights.

Performance testing with representative six human users (Aris + five engineers), native/synthetic execution loads clearly separated; e.g. 6 simulated executions × 5 durable events/s = 30 offered events/s, 10K/100K/1M knowledge records only where relevant. Specify hardware/dataset, cache, durability, concurrency, measurement boundaries and p50/p95/p99. Measure CPU/RAM/disk, latency, queue, throughput, terminal responsiveness and recovery; provider inference excluded from internal latency budgets. No fixed test-count or invented quality score. Refine provisional targets from evidence.

## 3. Consolidated verification gates

The following gates consolidate overlapping discussion checklists. They are requirements for the relevant milestone, not claims of passed tests or a demand to implement all at once. Explicit coverage mapping replaces redundant parallel audits; a single evidence package may satisfy several gates.

| Gate | Required evidence | Earliest gate |
|---|---|---|
| G01 Baseline | Confirm only `agent-hq-2`, current tree/status, actual frontend and available tests; no old repo inheritance | Preflight |
| G02 Backend feasibility | Candidate Rust/SDK/IPC/process/PTY experiment with actual build and cleanup; confirm framework before broad implementation | Technical proof |
| G03 DB feasibility | Actual SurrealDB version/license/SDK, persistence, strict schema, references, concurrent invariants, scoped query/graph/search, live changes, migration, backup/restore and resource measurement | Before broad backend modules |
| G04 Native subscription route | Actual versions/auth/billing path for each target, supported capability matrix, no prohibited fallback; stop if uncertain | Per provider before use |
| G05 Native session | Real create/discover as supported, correct target, message/output, permissions/interrupt/recovery; unsupported identified, no mock claims | First OpenCode slice, then each provider |
| G06 Session/command safety | Stable identity, isolation, exclusive managed reservation, uncertain dispatch not replayed, stale requests rejected | M01 |
| G07 Lifecycle/recovery | Browser detach and mode switch preserve actual session; Control Plane restart independent; Supervisor/DB/server failure reconcile honestly | M01 |
| G08 UX truth | Current office/HUD/dock/art preserved, responsive/a11y checks, actual status only, no fake LIVE or counters | M01 |
| G09 Work/evidence continuity | Real bounded work, human owner, scope/revision, native link, actual evidence, checkpoints and accepted outcome distinct from runtime completion | M01 |
| G10 Shared knowledge | Human and at least two authorized actual agents retrieve same current decision, cite sources, handle change and reject unauthorized retrieval | M01 |
| G11 Smart Memory | Correct provenance/scope/revisions, context restoration, revoked/superseded exclusion, no mandatory constraint loss, authorized handover | M01 |
| G12 Individual learning | Actual mistake or outcome → lesson → later retrieval/application, evidence and evaluation; no scope/privilege change | M01 progressive |
| G13 Anti-Slop | Real scoped findings, deterministic guards, valid evidence, review false-positive handling, finite retries and completion stop | M01 |
| G14 Native skills | Inventory, authorized deployment of compatible package, actual invocation evidence when supported, no overwrite/extra privilege | M01 per provider |
| G15 Agent coordination | Actual cross-provider message/request/response, offline inbox and safe delivery, correlation, independent cross-check, bounded loops | M01 |
| G16 Authority/security | Human auth/revocation, execution grant/MCP identity, OS isolation, protected secrets, production deny, negative path tests | From first proof; expanded before team |
| G17 Realtime correctness | Snapshot/replay/gap, dedupe, concurrent revisions, no unauthorized subscription/terminal control, slow client isolation | M01 |
| G18 Ops/release | Actual health, resource limits, reproducible build/deploy/rollback, coordinated restore and failure injection | Before server release |
| G19 Collaboration isolation | Separate authorized human accounts through browsers, personal/org scope, tenant data/search/graph/artifact/event isolation, actual shared work/decisions/review | M02 |
| G20 Full PM/SDLC | Product/requirement/roadmap, backlog/sprint/flow, work ownership, dependency/evidence/release distinction; real cycle | M03 |
| G21 Intelligence validity | Reproducible metrics, missing/stale context visible, learning evaluation with confounders, no surveillance or invented score | Progressive |
| G22 Resource/performance | Measured workload, p95/p99/footprint, graceful overload, actual limits and capacity, agreed budgets | M01 then team load |
| G23 Dogfooding | Actual real work and observed friction/benefit; personal alpha then collaborative alpha/team beta/operations/commercial readiness | Progressive |

Security gates apply at first exposure to the relevant risk; do not postpone basic isolation until the milestone label. Every test uses exact source/runtime/schema revisions and states limitations. Blocked/not-run is not pass. Where a target capability is unavailable, report impact and obtain decision; do not silently weaken milestone criteria.

## 4. Outstanding decisions and feasibility register

| ID | Open issue | Resolution / stop boundary |
|---|---|---|
| O01 | Current `agent-hq-2` checkout, Git status and visual refinement | Read-only preflight authorized separately; historical reports not current proof |
| O02 | Confirm Rust stack, server/executor contract and isolation | Small proof before broad module commitment |
| O03 | SurrealDB exact version/engine/edition/license, transaction and restore reliability | G03; bounded remediation, then request explicit fallback decision if needed |
| O04 | OpenCode, Claude Code and Codex installed version/native capabilities | G04/G05 separately; no invented parity |
| O05 | Native subscription-only billing/eligibility, user/account ownership, team and commercial terms | Separate decision as requested; before use by additional people or commercial distribution. Stop affected execution if uncertain |
| O06 | Sandbox/PTY/auth/toolchain compatibility; actual host/network boundaries | G02/G16; do not bypass protections to make integration work |
| O07 | Auth libraries, role/policy templates, retention/deletion, backup and recovery budgets | Validate and approve relevant scope before deployment |
| O08 | Load, storage, CPU/RAM, actual latency and cost | Measure; no server purchase or SLA assumed |
| O09 | Exact scope/dependencies/epic order, milestone acceptance | Phase 3 Master Implementation Roadmap, separate implementation mandate |
| O10 | Product utility, learning benefit and commercial readiness | Real-world V01–V05; no claims from demo |

## 5. Handoff to Phase 3

Phase 1 Product Definition and Phase 2 System Blueprint are conceptually discussed, not fully verified or approved in their entirety. This consolidated draft requires Aris's review. Next deliverable: Master Implementation Roadmap with thin vertical slices, epic dependencies, risk gates, ownership, scope exclusions and evidence. Keep first native proof small (OpenCode first) and validate SurrealDB/Rust/OS boundary early; sequence and implementation authorization to be decided separately. Do not create all domains/schemas or open an enterprise architecture program first. Do not revert approved choices, reintroduce rejected local connector/DEMO, replace native skills/runtime or allow paid inference.

Implementation mandates must identify repo, objective, scope/out-of-scope, authority, actual baseline, actionable steps, maintained todo, required checks/evidence, blocker handling and stop conditions. No unapproved writes to external DB/VM/production, Git push or deployment; no credential disclosure or global account changes. Keep repo housekeeping and preserve existing visual baseline. Stop after acceptance, report material blockers/limitations and seek necessary decision rather than looping indefinitely.

Source basis: current conversation Phase 2 sections 2.1–2.11 and subsequent explicit decisions/corrections, plus the available AHQ-MPB-001 v1.0 file inspected for product scope and supersessions. This is a synthesis, not fresh vendor documentation research or independent technical verification. No repository, server, runtime or database was modified or tested to produce it.

**End of Master System Blueprint — v1.0 Draft for Approval.**
