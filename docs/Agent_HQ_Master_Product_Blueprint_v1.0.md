# Agent HQ — Master Product Blueprint v1.0

**The Living Engineering Headquarters**  
*Where humans and AI build together.*

| Document control | Value |
|---|---|
| ID | AHQ-MPB-001 |
| Version | 1.0 — Draft for Approval |
| Date | 11 December 2026 |
| Product decision authority | Aris |
| Development baseline | `/Users/aris/Documents/agent-hq-2` |
| Implementation agent | OpenCode |
| Product phase | Phase 1 — Product Definition: nine domains discussed; consolidation submitted for approval |
| Design direction | Industrial Intelligence |

> Status: consolidated product proposal, not an implementation authorization or evidence of completed functionality. This document supersedes neither an explicitly approved decision nor a verified implementation contract. Once approved by Aris, it becomes the product reference for System Blueprint and later implementation. Scope changes require explicit approval.

## Reading and decision conventions

- **Fixed constraint**: a boundary previously stated by the user, or a retained baseline from the current product direction. It must not be relaxed silently.
- **Proposed requirement**: consolidated recommendation from Product Definition, subject to approval.
- **Candidate capability**: a longer-term possibility, not a committed feature or MVP obligation.
- **Unverified**: dependent on direct evidence, technical feasibility, provider policy, or current repository inspection.
- All scenario names, metrics, statuses, assignments and example releases are illustrative. No example is evidence that an integration, user, project, or organization exists.

# 01 — Executive Product Vision

Agent HQ is a unified engineering operating environment for human and AI workforce. It connects business goals, projects, Agile planning, native coding-agent execution, work context, engineering evidence, collaboration, decisions, software delivery and organizational learning in a living virtual headquarters.

The product serves independent developers, engineering managers who also code, small hybrid teams and, eventually, multi-team organizations. The recurring job is to know what to work on, execute it, coordinate contributors, resolve obstacles, and verify results without repeatedly reconstructing context across disparate tools.

The intended product outcomes are reduced coordination overhead, better continuity across sessions and people, timely intervention, reliable evidence-based completion, and a distinctive enjoyable daily workspace. These are hypotheses to validate through real usage, not measured benefits today.

The three pillars are Living Engineering Headquarters (spatial awareness and interaction), Universal Coding Agent Workspace (native execution through existing runtimes), and Future Project Management (work, Agile, SDLC and governance connected to execution).

The core operating loop is Plan → Collaborate → Execute → Verify → Deliver → Learn. The Living Work Item connects intent, ownership, execution and evidence throughout that loop.

# 02 — Product Identity & Positioning

**Positioning:** an engineering operating workspace for human–AI teams, combining three complementary pillars rather than replacing every engineering tool.

| Pillar | Primary value | Failure if isolated |
|---|---|---|
| Living Engineering Headquarters | See and interact with the workforce and work context | A decorative virtual office |
| Universal Coding Agent Workspace | Use actual coding sessions through native runtimes | A terminal or chat multiplexer |
| Future Project Management | Connect business intent, work, execution, quality and delivery | A conventional task tracker |

Four experience paradigms: Spatial Computing (observe), Mission Control (direct), Living Workspace (inspect), and Conversational Workforce (interact). These are design principles, not additional primary modes.

Primary users: solo developers, engineers using one or several coding agents, technical leads/reviewers, engineering managers, product owners, and relevant stakeholders with limited access. A manager with five engineers is the illustrative validation scenario, not an assertion about an existing Agent HQ organization.

The product is desktop-first and retains the current three-floor office artwork and visual identity. The working tagline is “Where humans and AI build together.” Brand naming and commercial positioning remain proposals.

# 03 — Product Principles

| ID | Principle | Requirement or boundary |
|---|---|---|
| P-01 | Human accountability | Each formal work item has a responsible human; AI cannot grant itself authority. |
| P-02 | Native execution | Preserve official runtime, authentication, sandbox and permission mechanisms. |
| P-03 | Subscription only | Use authorized existing subscriptions/configuration; no separate inference API charges, extra usage activation, automatic paid fallback or credit purchase. Stop if this cannot be verified. |
| P-04 | Truthful UI | No fake LIVE, simulated execution presented as real, invented counters, evidence or runtime health. No user-facing DEMO mode. |
| P-05 | Context continuity | Link relevant context across modes, people, work items and sessions; sharing remains authorized and explicit. |
| P-06 | Progressive complexity | Simple work stays simple; advanced organization workflows are introduced when useful. |
| P-07 | Privacy by design | No employee surveillance; personal content is private by default; least privilege and scoped disclosure. |
| P-08 | Evidence-driven completion | Runtime completion, work acceptance and release authorization remain distinct. |
| P-09 | Anti-Slop | Fit-for-purpose architecture, scoped changes, useful tests, real functionality, housekeeping, proportional review and stopping rules. |
| P-10 | Distributed execution | Local runtime and repository access remain on authorized hosts; credentials are not shared through Agent HQ. |
| P-11 | Preserve product baseline | Continue `agent-hq-2`; do not inherit the superseded repository or concept. Retain current artwork, three modes, one-row HUD and adaptive dock. |
| P-12 | Capability honesty | Unsupported actions are unavailable or use a supported native surface. Unknown and stale are valid states. |

# 04 — Hybrid Organization & Workforce (1.1)

The organization is a boundary of membership, authorization, shared work, policies and collaboration. Personal workspace is a complete experience, not a simulated organization. Team membership is flexible; a person can participate in multiple projects and teams. Job title, work responsibility and system permission are distinct.

Human roles may include organization owner, administrator, engineering manager, product owner, Scrum Master, technical lead, engineer, reviewer, stakeholder and guest. A small team may combine responsibilities. Scrum accountabilities remain human; an AI profile is not a formal Scrum accountability. System access must be enforced separately from labels and job titles.

AI profiles have stable identity, visual character, role, instructions, skills, preferred supported runtime, owner and applicable policy. A profile is configuration, not proof of competence or an executing process. An AI profile can be personal, shared within a team, or organizational. Shared profiles do not imply shared provider accounts, shared internal model memory or automatic access to resources.

Distinguish the human member, AI profile, runtime, model, native session, host, workspace and work item. A session has its own provider-native identity and execution context. Switching runtime requires an explicit, authorized handover; internal conversation state is not assumed portable.

Human work ownership may be supplemented by contributors, AI executors, reviewers and decision authorities. A human can work without AI. Presence is not a measure of productivity. Human presence and AI execution state are separate concepts.

Candidate delegation levels: Advisory; Assisted Execution; Bounded Delegation; Supervised Coordination. Start with human-led coordination. Advanced execution cannot expand native permissions or organization access.

Distributed organization proposal: each engineer has a local connector and legitimate provider authentication; the shared organization service holds authorized work and collaboration context. No automatic remote filesystem access, transcript upload or credential sharing. Manager authority to inspect or operate another person's session is separate from project membership and must be expressly granted where supported.

# 05 — Product & Project Management (1.2)

Distinguish product (ongoing value), project (bounded initiative), portfolio (collection of products/projects), milestone (verifiable achievement), release (published version) and work item (unit of work). Projects may exist without a product parent. Portfolio hierarchy is optional for personal use and small teams.

Product Workspace manages vision, goals, requirements, roadmap, feedback and initiatives. Project War Room is the contextual entry point for work, team, dependencies, repository references, decisions, quality and delivery. Portfolio Command Center gives authorized leaders a cross-project perspective rather than a separate source of project status.

Requirements retain source, rationale, scope, constraints, acceptance criteria, revision and linked work. Roadmaps may use Now–Next–Later, target dates, goals and dependencies; estimates and commitments are distinct. Milestones require defined outcomes and evidence, not merely task count.

Projects may link several repositories and environments. A repository may support multiple initiatives. Association does not confer Git, filesystem or infrastructure access. Branch, commit, PR, worktree and artifact links should be captured when relevant and actually known.

Project Context Hub assembles relevant goals, standards, architecture, decisions, work history and current constraints. Accepted decisions must be distinguishable from proposals or superseded records. Authorized information only is shared with coding runtimes.

Work allocation is planned responsibility and capacity, not employee monitoring. Dependency links distinguish confirmed relationships from AI proposals. An unresolved confirmed dependency can inform attention and delivery risk. Project completion and release state are separate from work lifecycle.

# 06 — Future Agile & Scrum (1.3)

Support Scrum and continuous-flow work using common work-item concepts. Scrum is not an SDLC, and AI does not replace Scrum Team accountabilities. The Product Owner is accountable for Product Backlog management; Developers plan and adapt execution; Scrum Master supports Scrum effectiveness.

| Scrum concept | Proposed experience |
|---|---|
| Product Goal and Product Backlog | Strategic objective and ordered backlog |
| Refinement | Ongoing clarification, splitting, sizing and dependency analysis |
| Sprint Planning | Mission Planning: why, what, how |
| Sprint Goal and Sprint Backlog | Sprint workspace with objective, selected work and plan |
| Daily Scrum | Developer-led inspection and adaptation, supported by briefing |
| Increment and Definition of Done | Usable increment meeting shared quality standard |
| Sprint Review | Inspect outcome with stakeholders and adapt backlog |
| Sprint Retrospective | Team learning and improvement actions |

Refinement is not required to be a separate formal event. Scope can be clarified and renegotiated during the Sprint without endangering the Sprint Goal. Review is not a mandatory release authorization gate. AI-generated backlog changes remain proposals until authorized. A task's acceptance criteria differ from the shared Definition of Done.

Sprint views may include board, work list, workforce, evidence and office context. They are different perspectives over the same work state. Track blocker conditions separately from lifecycle where appropriate. Human capacity, review capacity, dependencies and integration work matter more than number of AI sessions; AI sessions are not human-equivalent FTEs or story points.

Kanban candidate: explicit workflow, work-in-progress control, flow metrics and continuous delivery. Scrumban/custom workflows are later configuration options; avoid building separate engines for each method.

# 07 — Living Work Item & SDLC (1.4)

The Living Work Item is the operational heart of the product. It connects goals, requirement, responsible human, contributors, sessions, repository context, mandate, conversation, artifacts, blockers, review findings, evidence, decisions and outcomes.

A minimal work item needs a title and enough context to be useful. Formal delegation needs a responsible human and scope appropriate to the risk. Additional specification and evidence are progressively required by policy. Types may include epic, feature, story, task, bug, research, experiment, debt, security, incident and documentation. Research can succeed without implementation; a negative experiment can be valid if it meets its objective.

Proposed Work Specification: objective, scope, out of scope, constraints, expected deliverables, acceptance criteria, authorized environment/actions and stop conditions. Version the specification and link the revision used by an execution session. A specification or prompt is not a security enforcement mechanism.

SDLC activities: discovery, planning, design, implementation, verification, review, delivery and learning. Activities may iterate, overlap, or be unnecessary for a lightweight change; no mandatory waterfall.

Keep distinct dimensions: work lifecycle; SDLC activity; provider execution state; connection/freshness; attention/blocker state; evidence/quality state; delivery state. Suggested basic workflow: Backlog → To Do → In Progress → In Review → Done, with changes requested and blocked conditions. Support cancellation or archival without erasing relevant history. Runtime turn completion never automatically makes work Done.

Execution patterns: manual human-only; AI-assisted; bounded AI delegation; multi-agent and multi-human collaboration. Link multiple sessions to work with an explicit active context. Use workspace identity and isolation where needed to avoid conflicting changes; no unapproved worktree, branch, merge or deletion operations.

Work Context Engine proposal: use authorized relationships and deterministic templates first. AI summarization is optional through supported subscription-only native runtime. Show what information is being shared; prevent stale decisions from masquerading as current instructions.

Evidence includes code references, test/build output, visual artifacts, research results, runtime events and delivery records. Distinguish reported claims, observed events, artifact-backed results, verified criteria and accepted decisions. These are different provenance and verification properties, not an automatic confidence ladder. Track revision, environment, time, source and applicable criteria. Reassess relevance after code changes.

Handover Package includes current scope, revisions, decisions, changes, evidence, open findings, remaining work, blockers and access needs. It transfers authorized work context, not provider credentials. A change in human ownership requires a separate authorized action.

# 08 — Real Agent Connectivity (1.5)

Agent HQ is a client and coordination layer, not a new coding engine. Runtime remains responsible for inference, execution, native sessions, tool permissions and authentication.

**Fixed subscription boundary:** OpenCode uses the user's existing permitted configuration; Codex must use the supported ChatGPT Plus route for Aris; Claude Code must run through the official unmodified interactive CLI with the user's subscription. No Claude Agent SDK or separately billed inference API for this integration. No token extraction, unofficial OAuth workaround, shared credentials, automatic paid fallback, extra usage activation or credit purchase. If subscription-only billing cannot be established, stop the affected execution and report the limitation. Organizational hosting costs are separate from inference policy.

| Runtime | Candidate integration | Feasibility status |
|---|---|---|
| OpenCode | Official server/client, structured messages and events | First proof target; installed version/configuration not verified here |
| Codex | Official App Server, native ChatGPT authentication | Personal Plus eligibility and billing path require actual verification; commercial distribution is separate |
| Claude Code | Official interactive CLI hosted by PTY, optionally documented hooks for observation | Native CLI interaction and hook capabilities require proof; no SDK/API substitute |

Provider capability discovery precedes UI feature activation. Do not claim parity. Distinguish observed, interactive and managed session relationships; these describe access and lifecycle, not interchangeable control rights. Arbitrary external-session attachment is unverified. Existing session discovery may require shared server or explicit runtime setup.

A session identity includes native ID plus suitable provider/runtime/host/owner scope; titles are not identity. Keep provider-native history authoritative for execution. Agent HQ owns its application metadata and work links. Discovery must let users choose what appears in the workspace; historical session, registered profile, visible character and running session counts are not interchangeable.

Reliable messaging requires target identity, deduplication, acknowledgement where supported, uncertain delivery handling and reconnect reconciliation. Never automatically resend an uncertain mutating instruction. Connection failure means the latest runtime state may be unknown; it does not prove execution has stopped. Closing a UI is different from interrupting a process. Background continuation depends on verified process ownership and lifecycle.

Distributed connectivity candidate: local connector on authorized hosts; shared service for authenticated membership, scoped state, routing and work collaboration. Do not expose native runtime endpoints directly to the internet or send credentials to the browser. Cross-host commands require explicit authority and enforceable boundaries; defer until separately proven.

MCP or equivalent official tools are candidates for agents to read authorized specifications/decisions and report blockers or submit evidence. They must not let an agent approve its own work, expand scope or grant itself access. Tool integration is separate from session connectivity.

Feasibility tests must demonstrate real runtime identity, list/create/resume as supported, send/receive, events, permission/attention, interruption, reconnect, isolated sessions, subscription path and non-destructive cleanup. Use isolated test workspaces; no global auth/config changes or impact on ongoing sessions without permission. Report unsupported features instead of simulating them. Verify installed versions and current terms during Phase 2, especially for distribution and automated inference.

# 09 — Human–AI Collaboration (1.6)

One communication experience can offer human DMs, native AI conversations, team/project channels, work discussions and eventually group meetings with AI. Preserve participant identity, message provenance, access scope and active work context. Personal conversations are private by default; shared results need explicit authorized disclosure.

Ask (advice), Delegate (scoped execution), and Request Review (inspection of a specific revision) are distinct actions. Mention is not permission. Discussion is not automatically a command. Conversation-to-Action can propose work items, decisions, blockers or reviews for confirmation; AI cannot silently turn ordinary discussion into execution.

AI can ask for clarification, report a blocker, request supported native permission, submit evidence or request review. Route routine permission to the authorized session operator; route business/scope decisions to the appropriate human. Needs You is a personal queue, not every alert in the organization.

Cross-agent collaboration patterns: sequential handover, parallel independent work, independent review, comparative analysis. Start with manual coordination, then assisted coordination. Bounded orchestration is later and requires verified runtime support, scoped actions, iteration/concurrency limits, stop conditions and interruption. No uncontrolled agent-to-agent loops. Group AI participation is invoked explicitly, not a response to every message. Native CLI terminal is a valid experience if structured chat is unavailable.

Meeting Room connects synchronous/asynchronous discussion to work and decisions. Text-based collaboration first; voice/video is a candidate later. Shared knowledge distinguishes raw conversations, drafts, accepted knowledge and superseded information. Decision records include alternatives, evidence, authorized decider, rationale, scope and validity.

# 10 — Quality, Governance & Delivery (1.7)

Quality is correctness and fitness; governance is direction and authority; security protects resources; delivery integrates and releases; operations validates outcomes after release. Review is proportional to risk and not an indefinite audit process.

Proposed governance hierarchy: organization, team, project, repository and work specification. Rules lower in the hierarchy cannot override security constraints. Distinguish enforced controls from advisory instructions. Reference existing repository policies rather than duplicating them.

Anti-Slop principles: no unnecessary abstraction, fake functionality, scope creep, duplicate/dead code within scope, fabricated results, superficial tests, security bypass or endless reviews. Useful work has a clear outcome, criteria, evidence and completion rule. Minor unrelated improvements are proposed for backlog, not silently implemented.

Quality gates can be Passed, Failed, Pending, Not Applicable, Stale or Unknown; never pass because evidence is absent. Risk-based templates (lightweight, standard, high assurance, critical) are candidates. Testing and review apply throughout SDLC, with appropriate coverage and authorized environments. Agent HQ links existing test tools, repositories and pipeline results, not a replacement testing engine.

Review findings should identify revision, impact, evidence, status and resolution. Reviewer independence is based on mandate and actual inspection, not merely provider name. Human acceptance applies as policy requires; AI cannot approve its own deliverable. Reopen only affected checks when evidence becomes stale. Distinguish runtime permission, work approval and release authorization; each has its own target, scope and authority. Replayed or expired requests cannot authorize new actions.

Environment identity and access matter more than labels. Production/DB/infrastructure writes, push, merge or deploy require the applicable explicit authorization. Shared work assignment does not grant resource credentials. Default to least privilege and preserve runtime sandbox. Treat untrusted chat, repository and tool content as data; do not automatically obey instructions embedded in it. Redact secrets, isolate tenants, enforce authorization server-side and locally where applicable.

Release Workspace links scope, version/revision, readiness, evidence, target, authorization, deployment results and recovery plan. Work Done is not equivalent to released. CI/CD integration maturity: manual evidence links, live observation, later authorized execution. No need to require CI provider integration for initial personal use. Operations records incidents, impact, mitigation, related releases, confirmed or unknown root cause and corrective action. Agent HQ does not replace monitoring platforms or automatically modify production.

Audit relevant engineering actions and decisions with source, identity, time and scope, access and retention policies. Do not capture private unrelated employee activity.

# 11 — Engineering Intelligence (1.8)

Purpose: situational awareness, not surveillance. Observe → understand → analyze → recommend → human decides and acts → learn. Start with descriptive and deterministic information, add diagnostic assistance, then predictive/prescriptive features only after sufficient evidence.

Domains: operational awareness; project and sprint conditions; workforce and AI session visibility; flow analytics; dependencies; quality; delivery; organizational learning.

| Intelligence | Initial approach | Later possibility |
|---|---|---|
| Project condition | Transparent scope, blocker, review, quality and delivery indicators | Contextual diagnostics |
| Flow | Defined lead/cycle time, throughput, WIP, blocked duration, review wait | Statistical forecasting |
| Workforce | Assignments, planned capacity, review queue | Capacity planning assistance |
| AI contribution | Linked sessions and results; observed provider state | Matched work-category effectiveness study |
| Quality | Recorded findings, evidence and verification | Recurrence and freshness analysis |
| Delivery | Rule-based readiness | Empirically validated forecasting |
| Knowledge | Linked requirements, decisions, evidence and releases | Knowledge graph interface and retrieval |

Record sources, definitions, event time, freshness, missing coverage and uncertainty. Distinguish facts, interpretations and proposals. Do not invent overall health percentages or compare productivity using online time, prompt count, token count, lines of code, agent count or raw task totals. No claim of causal AI improvement without suitable comparison and methodology. Forecasting must be backtested; a simple scenario based on throughput assumptions is not a probabilistic prediction.

Deterministic queries/rules and statistical calculation do not require LLM inference. Optional reasoning uses authorized native runtimes and existing subscriptions only, subject to verified provider terms, explicit scope and usage limits. An individual subscription is not an unrestricted shared inference backend. If AI is unavailable, basic analytics still work.

Insights should have source, context, owner, relevance, suggested action and resolution. Avoid repetitive alerts. Unknown is valid. Learning actions may become proposed work or policy changes, not automatic changes. No new model training or graph/vector database is required by the product concept.

# 12 — Unified Product Experience (1.9)

Retain three primary modes: Office (observe and interact spatially), Communication (human/AI conversation), Multi-Agent (coordinate native sessions). Management destinations are accessible through Menu, contextual links and later global search; not additional primary modes.

Preserve existing three-floor artwork and room navigation/camera. Unified HUD and Adaptive Control Dock each target one row. Office viewport and conversation pane scroll/size independently. Use progressive disclosure, real connection indicators only, contextual controls and compact composer. No user-facing DEMO mode; test fixtures remain internal and never impersonate live data.

Visual system: Industrial Intelligence; precision, steel navy, warm gold, restrained contrast, professional and alive without neon or decorative motion that implies false work. Core colors: midnight #0C1825; deep #08131F; steel #192C3C; elevated #203545; border #405460; muted #8293A3; platinum #D5DFE5; gold #D8B56B. Preserve the visual refinement mandate: detailed character system, environment layering, world-space interaction, conversation, inline requests and visual craftsmanship. Illustrative wireframes from discussions do not replace the current artwork or prescribe final pixels.

Human and AI characters are distinguishable. Show actual status with freshness; ambient motion is separate from activity. No baked fake workers or numbers. Use anchored nameplates, collision/priority handling, reduced motion, keyboard navigation, contrast and accessible status text. Provide direct non-spatial navigation; users must not walk avatars to perform normal work. Desktop-first macOS and Windows; Linux candidate; mobile/tablet companion later. Platform support requires actual OS evidence, not merely cross-platform framework selection.

Personal workspace should be useful without an organization, project or AI connection as appropriate. New users see an honest empty office and useful next steps. Preserve selected organization/project/work/entity context when switching modes where relevant; never confuse UI context with authorization or automatic prompt execution.

# 13 — Information Architecture

| Surface | Main responsibility | Entry points |
|---|---|---|
| Office | Spatial workforce, room inspection, attention and work awareness | Primary mode |
| Communication | Direct human/AI conversations and authorized shared discussion | Primary mode |
| Multi-Agent | Session selection, parallel panes, context grouping | Primary mode |
| Organization | Membership, teams, AI profiles, authority | Menu/context |
| Projects | Product goals, projects, roadmap, requirements and portfolio | Menu/context |
| Agile | Backlog, sprint, flow, review and retrospective | Menu/context |
| Work | My Work, work details, assignment and lifecycle | HUD Tasks/Menu/context |
| Quality & Delivery | Evidence, reviews, release and incidents | Menu/context |
| Intelligence | Team/project metrics and explainable insights | Menu/Command Center |
| Knowledge | Standards, decisions, relevant documentation and skills | Menu/Storage |
| Connectivity & Settings | Native runtimes, local hosts, access and preferences | Menu/account |

The table is a logical grouping, not a mandated menu count or new navigation redesign. Global HUD: identity, context, mode navigation, menu, meaningful connection status, Needs You, Sessions, Tasks, Approvals, contextual View and account. Dock: floor/rooms/project/zoom for Office, conversation filters for Communication, session/layout/group filters for Multi-Agent as relevant. Prevent duplicate counters; Needs You may overlap with Approvals.

Room affordances (not compulsory modules): Reception onboarding; Waiting Area standby without false status; Command Center coordination/decisions; Planning Room goals/backlog; Meeting Room collaboration; Development implementation; Research discovery; Focus Room individual work; Operations quality/delivery; Storage knowledge/evidence; Pantry social space; Restroom environmental art. Keep existing floor plan.

# 14 — User Journeys

**J1 Personal onboarding:** establish personal workspace → connect an installed authorized runtime → choose or create actual session → converse → handle native attention → recover session/work context after UI restart. No mandatory project or organization configuration before coding.

**J2 Personal engineering:** create a work item → define scope → link native session → execute in authorized local repository → inspect result → link evidence → record outcome. Manual work remains supported.

**J3 Manager + engineer:** invite member → authorize project access → assign work → engineer accepts and links their own runtime → share relevant status and result → request human review → authorized decision → retain history. Manager cannot access private chats or host automatically.

**J4 Five-engineer team:** set Product/Sprint Goal → refine backlog and plan capacity → work in parallel manually or with native agents → resolve blockers and review findings → verify increment → evaluate outcome and adapt backlog. This is the team validation scenario, not a mandatory org structure.

**J5 Cross-provider handover:** operator selects scope and artifacts → shares authorized context → recipient starts/resumes their own native session → verifies latest revision and remaining work → continues. No paid fallback, credential transfer or implicit shared model state.

**J6 Attention/recovery:** runtime requires input or permission → authorized operator notified → open exact session and request → resolve natively → reconcile authoritative result → clear resolved indicator. If disconnected or uncertain, show status and recovery action; do not pretend success.

**J7 Delivery:** work acceptance → link release and exact revision → inspect evidence/readiness → authorized release decision → deploy through existing permitted process → record actual outcome and feedback. Deployment execution is not MVP requirement.

# 15 — Functional Capability Matrix

Milestone classification below is proposed. M1 is personal, M2 collaborative, M3 integrated Future PM, L later/conditional. No cell asserts current implementation.

| Capability ID | Capability | Target |
|---|---|---|
| UX-01 | Current office artwork, refined characters, HUD/dock, three modes, honest empty state | M1 |
| UX-02 | Shared UI context, accessibility and responsive desktop | M1 |
| RC-01 | Native OpenCode connectivity proof and supported session operations | M1 |
| RC-02 | Codex Plus native integration proof | M1 target, gated |
| RC-03 | Claude Code official interactive CLI integration proof | M1 target, gated |
| RC-04 | Real multi-session workspace, streaming/native terminal, supported attention | M1 |
| RC-05 | Session identity, reliable messaging, recovery, local persistence | M1 |
| WK-01 | Personal project and work item, scope, status and session links | M1 |
| WK-02 | Basic evidence, result record and manual handover | M1 |
| AT-01 | Needs You, local notifications and actual request resolution | M1 |
| OR-01 | Membership, invitations, roles, teams and AI profile sharing | M2 |
| OR-02 | Distributed connectors, authorized shared status and isolation | M2 |
| CO-01 | Human DMs, project/work discussion and context links | M2 |
| WK-03 | Assignment, shared work, blockers, evidence and human review | M2 |
| GV-01 | Basic authority, decision records, audit and environment safety | M1 basic; M2 shared |
| PM-01 | Product/project goals, requirements, roadmap, milestones | M3 |
| AG-01 | Backlog, sprint goal/planning/board/review/retro, basic Kanban | M3 |
| QD-01 | Standards, Anti-Slop, DoD, review findings and quality gate records | M3 |
| QD-02 | Release tracking and readiness evidence, no automatic deployment | M3 |
| IN-01 | Explainable project conditions, dependencies, flow and review analytics | M3 |
| KN-01 | Accepted decisions, project knowledge and linked artifacts | M2 basic; M3 extended |
| CO-02 | AI group discussions, conversation-to-action and assisted orchestration | L |
| RC-06 | Arbitrary external attachment, remote operation, agent tools/MCP | L, separately gated |
| IN-02 | AI effectiveness, conversational insights, forecasting, knowledge graph | L, evidence-dependent |
| QD-03 | Automated evidence collection, CI/CD observation, authorized pipeline execution | L |
| UX-03 | Mobile companion, voice/video, advanced cross-platform support | L |

# 16 — MVP Scope

The full vision is not the MVP. Proposed first usable milestone: **Personal AI Engineering Headquarters**. The narrowest engineering proof is one real OpenCode session performing a bounded real work item, with conversation, attention where supported, evidence and context recovery. This proof is not completion of M1. The M1 target includes OpenCode, Codex and Claude Code CLI; if any target cannot be implemented through the required native subscription path, report the gap and obtain a product decision before changing milestone criteria. Do not silently substitute API inference or claim three-provider coverage.

M1 includes usable current visual shell, actual native sessions, multi-session control, honest state, local persistence/recovery, personal project/work links, basic evidence, supported attention and safe native permission. It does not require a shared organization server, autonomous orchestration, forecasting, full Scrum, production deployment, enterprise admin or mobile.

M2 Collaborative Headquarters: manager and one engineer on distinct hosts, then expansion to a small team. Membership, scoped project access, human communication, distributed connectors, shared work and evidence, review, decision and handover. No automatic remote control of another host or private transcript access.

M3 Future Project Management Headquarters: five-engineer scenario, full basic Product/Project/Agile loop, work and SDLC coordination, proportionate governance, release tracking and meaningful team intelligence. Validate actual value before adding advanced modules.

Security, truthfulness, authorization and reliability are cross-cutting from the first proof, not postponed until a governance milestone.

# 17 — Product Roadmap

Retain the proposed four-phase master plan; milestone groups define usable outcomes and are not a new independent implementation sequence.

| Phase | Expected output | Status |
|---|---|---|
| 1 Product Definition | This consolidated blueprint, explicit approval and MVP boundary | All nine domains discussed; approval pending |
| 2 System Blueprint | Feasibility proofs, domain model, architecture, connectivity, data/persistence, auth/security, sync, cross-platform and verification design | Not started as an approved implementation mandate |
| 3 Product Engineering | E01–E10 below, with working slices and evidence | New blueprint execution not authorized |
| 4 Real Workforce Validation | Personal Alpha, Collaborative Alpha, Team Beta, operational and commercial readiness | Not started |

Proposed Phase 3 sequence from previous plan: E01 Engineering Foundation; E02 Living Workspace Experience; E03 Real Agent Connectivity; E04 Personal Engineering Workspace; E05 Distributed Organization; E06 Project & Living Work Items; E07 Future Agile Management; E08 Collaborative Engineering SDLC; E09 Engineering Intelligence; E10 Product Readiness. M1 maps principally to E01–E04, with the minimal work-item slice needed for end-to-end proof (rather than waiting for the full E06 domain). M2 maps to E05–E06 and collaboration/review basics. M3 maps to E07–E09 plus readiness features. This is a proposed dependency mapping, not authorization to reorder approved tasks. Foundational safety and testing apply throughout.

Phase 2 should prove high-risk connectivity early before irreversible architecture choices. It is not a request to build all providers before learning from the first one. Use narrow proofs, then design common adapter contracts from real capabilities. No premature database/framework selection or enterprise architecture.

Validation: use Agent HQ to manage its own development. Personal alpha proves real daily use; collaborative alpha proves two-host workflow; team beta proves a sprint with five engineers if available; operational readiness proves reliability/security/usability; commercial readiness additionally validates distribution terms, licensing, packaging, support and pricing. Do not assert market fit without actual user evidence.

# 18 — Product Acceptance Criteria

These are proposed product gates, not implementation test results. Phase 2 converts each into measurable technical criteria. Unsupported features remain explicitly excluded or blocked; any milestone change requires Aris's decision.

| ID | Gate | Required evidence |
|---|---|---|
| A01 | Honest product state | Empty workspace has no fabricated workers, session counts, results or LIVE/DEMO behavior; status provenance inspectable. |
| A02 | Native subscription route | Actual runtime, version, supported authentication and billing boundary checked without exposing secrets; no API fallback. Test for prohibited usage path; stop if uncertain. |
| A03 | Real session interaction | Bounded prompt to correct native session, actual response/stream or native terminal interaction, recorded supported operations. |
| A04 | Session isolation | Two distinct sessions cannot receive each other's messages/permissions; host and identity scope verified. |
| A05 | Attention correctness | Actual supported permission/input request appears for correct operator, opens correct request, resolves only on authoritative outcome. Unsupported controls absent/disabled with reason. |
| A06 | Recovery | UI/connector interruption handled, stale status honest, no duplicate instructions or transcript events; uncertain sends never retried blindly. |
| A07 | Work continuity | A real work item links a native session, human owner, scope and actual result/evidence; reopening preserves context; AI completion does not set Done. |
| A08 | Experience continuity | Office, Communication and Multi-Agent retain relevant selection; current art/layout preserved; HUD/dock fit supported widths; keyboard/reduced motion and visual checks documented. |
| A09 | Local privacy and safety | No secret exposure, unapproved config change, cross-session access, or unsafe process lifecycle. Verify applicable OS support; report untested OS. |
| A10 | Distributed collaboration | Manager and engineer on separate hosts collaborate on one work item using their own authorized runtime; membership and project isolation tested. |
| A11 | Shared authority | Unauthorized reads/commands denied; private transcript not exposed; formal review, runtime permission and release authorization separate. |
| A12 | Agile workflow | Team can establish goal, refine/select work, adapt sprint/flow, record review/retro and maintain accurate shared statuses. |
| A13 | Quality and delivery | Link evidence to revision, record review findings and resolution, distinguish acceptance/readiness/deployment; no production execution without authorization. |
| A14 | Intelligence accuracy | Metrics reproducible from known source and definition; missing/stale information disclosed; no fabricated health or individual productivity ranking. |
| A15 | Dogfooding | Real work completed via Agent HQ with observed user feedback, friction and defects documented; no reliance on scripted UI demos alone. |

A01–A09 support M1 (A02–A06 for each capability/provider claimed, not all operations assumed supported). A10–A11 gate M2. A12–A14 gate M3. A15 is progressive for all milestones. Acceptance evidence may include sanitized logs, real session identifiers, tests, screenshots, actual artifacts and human review. Never disclose credentials. Track blockers, deviations and acceptance decisions. Exact numeric performance goals are to be specified after baseline measurement.

# 19 — Non-Goals & Constraints

Agent HQ is not a new LLM provider, inference API reseller, coding engine, IDE replacement, Git host, CI/CD engine, cloud infrastructure provider, HRIS, employee monitoring tool, game or fully autonomous organization. Do not rebuild existing engineering tools where linking suffices.

Fixed product boundary: `agent-hq-2` only; no inheritance or inspection of superseded Agent HQ repo/concept without explicit authorization. Maintain current three primary modes and artwork. No user-facing DEMO or fake live status. Native existing subscriptions only, especially Claude CLI-only and Codex Plus for Aris. No provider credential extraction, shared accounts, automatic extra usage or paid API route.

No unauthorized push, deployment, external configuration changes, database writes or production operations. This blueprint authorizes no tool execution or code modification. OpenCode instructions will be issued separately when appropriate, with scope, permissions, tests, evidence, stop conditions and maintained todo list. Do not turn a recommendation into authorization. Preserve housekeeping and Anti-Slop; no indefinite audit or uncontrolled expansion.

# 20 — Outstanding Decisions & Feasibility Risks

## Current baseline (reported, not directly inspected for this document)

- Current product is AI Studio-derived `agent-hq-2`, previously reported as React/TypeScript/Vite frontend with local fixtures and simulated actions; real backend, provider connections and persistence were not established by those reports.
- Refactoring closure was reported with 58 passing tests and lint/type/build/preview checks. These are historical reported results, not current independently verified state. The later Git checkpoint and visual refinement completion are not confirmed in this conversation.
- No actual installed runtime, current repository tree, credentials, team deployment, subscription billing behavior or distributed host has been tested while consolidating this blueprint.

| ID | Decision or risk | Resolution owner / gate |
|---|---|---|
| D01 | Approve product identity, scope, principles, milestone targets and exclusions | Aris before formal System Blueprint adoption |
| D02 | Confirm current repo/visual milestone/Git status against actual evidence | Read-only discovery in Phase 2 or separately authorized check |
| D03 | Verify OpenCode native server, authentication and allowed existing configuration | Isolated runtime proof |
| D04 | Verify Codex Plus native App Server route, account policy and paid fallback boundaries | Isolated proof and current official terms |
| D05 | Verify Claude official interactive CLI and supported hooks/terminal capability without SDK or paid API | Isolated proof and current official terms |
| D06 | Determine permitted personal, internal team and commercial distribution; no assumed commercial eligibility | Current provider terms and appropriate review before distribution |
| D07 | Decide exact AI profile ownership, shared transcript defaults, and cross-host control policy | Product/security design; explicit approval |
| D08 | Choose data model, database, local service, desktop framework, transport and hosting | Phase 2, based on proof; no technology locked here |
| D09 | Define offline lifecycle, sync conflicts, authorization, tenancy, retention and data export | Phase 2 security/data design |
| D10 | Confirm platform scope (macOS and Windows initial target; Linux later candidate) and actual test devices | Phase 2/3 platform validation |
| D11 | Choose depth of personal work items, shared review and Agile workflows per milestone | MVP scope approval; prevent scope creep |
| D12 | Establish performance budgets and analytics definitions from actual baseline | Phase 2/3 empirical measurements |
| D13 | Validate usefulness, review overhead, usability and commercial demand | Dogfooding and real user validation |

Primary risks: provider terms and CLI limitations; billing misconfiguration; unsafe remote execution; exposure of private data/secrets; duplicate instruction delivery; fabricated runtime state; context drift; excessive review overhead; scope explosion; premature abstractions. Mitigate through capability-driven proofs, least privilege, honest UI, progressive disclosure and small end-to-end slices.

## Approval gate

Recommended decision: approve the product direction and explicit constraints, then adopt the proposed milestone scope (with provider feasibility gates) or record bounded changes. Approval of this product document does not grant runtime, filesystem, Git, infrastructure, production or billing authorization. Once approved, Phase 2 begins with a conceptual domain model and scoped technical feasibility planning; actual execution requires appropriate separate authorization.

**End of Product Definition — Draft v1.0.**
