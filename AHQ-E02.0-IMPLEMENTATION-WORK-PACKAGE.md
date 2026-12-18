# AHQ-E02.0 — Living Workspace Experience: Implementation Work Package

Status: **READY FOR FINAL PM ACCEPTANCE** (revised per AHQ-E02.0-R1).
This document is a planning artifact only; it authorizes no
implementation. Implementation GO remains a separate PM decision.
Baseline: HEAD `ba0cf015288a7d6ae7cd08c742693875d60c6cef`, branch `main`.

Slice name (PM-fixed): **Personal Living Workspace Foundation**.

## PM decisions applied (binding, AHQ-E02.0-R1 §1)

- **H1 — Native OpenCode in E02: REJECT.** E02 implements no OpenCode
  process spawning, native session creation/message/resume, native
  event streaming, transcript synchronization, native cancellation,
  or native lifecycle management. All of that remains E03 scope.
  POC-03/POC-07 remain accepted feasibility evidence and are not repeated.
- **H2 — Workspace registration: APPROVE.** One CP-configured root
  directory; only workspaces under it may be registered/listed/
  selected; canonical-path, symlink, traversal, and filesystem-boundary
  validation are mandatory; the browser never supplies arbitrary
  filesystem paths; no picker UI in this slice.
- **H3 — Human authentication: APPROVE WITH CONDITIONS.** Real
  authentication, minimal scope for the initial owner: Argon2id
  password hashing, opaque server-managed session tokens persisted in
  SurrealDB, Secure HttpOnly cookie, SameSite + CSRF protection,
  expiration, revocation and rotation, rate limiting, working
  login/logout, and secure first-owner provisioning with **no default
  or source-embedded credential**. Public registration, multi-user
  administration, invitations, SSO, passkeys, full MFA management,
  and organization membership are excluded from E02.
- **H4 — Model selection: APPROVE (native runtime default)** as an
  **E03** decision: no model picker/override in E02; in E03 use the
  already-authorized native runtime configuration, record provider/
  model identity only from actual runtime evidence (else UNVERIFIED),
  never fabricate it, and never use paid inference/API fallback or
  unofficial auth.

## A. Product outcome

**Problem.** The current frontend is a seeded demonstration with zero
backend calls: nothing it shows is real, so it cannot be trusted or
used for actual work.

**Experience delivered.** The user logs in, is recognized, sees the
actual registered workspaces, picks one, and sees their real Agent
Profile and routing configuration inside the familiar Living
Workspace (Office / Communication / Multi-Agent, visual baseline
unchanged). Where no native session exists yet, the UI says so
honestly. The choice survives reload; logout truly revokes the
session.

**User flow.**

1. Open Agent HQ → login screen (initial owner account).
2. Enter credentials → server validates → HttpOnly session cookie.
3. Workspace list loads from the CP registry (only directories under
   the configured root, only the caller's own registrations).
4. Select a workspace → selection is stored server-side for the user.
5. Living Workspace renders with that selection; Agent Profile and
   routing configuration load from SurrealDB (provenance visible,
   revision shown).
6. Communication and Multi-Agent show truthful empty states — no
   seeded or fabricated sessions (native activation is E03).
7. Browser reload → same workspace/profile restored from server.
8. Logout → session revoked server-side; the old cookie is dead.

**Definition of success.** Steps 1–8 work against the real backend
with no seeded activity anywhere in normal operation; every displayed
fact traces to SurrealDB/CP records; visual baseline (Industrial
Intelligence, three-floor artwork, one-row HUD, Adaptive Control
Dock, independent conversation panel) is preserved.

## B. Current implementation

**Frontend reusable (SOURCE VERIFIED).** React 19 + Vite + Tailwind 4.
`src/App.tsx` owns state and passes props to
`CommunicationWorkspace`, `ConversationTimeline`, `SessionNavigator`,
`OfficeFloorplan`, `InspectorPanel`, `UnifiedHUD`,
`OfficeControlDock`, and shared request primitives. Session status
type already includes `live|needs-you|idle|historical|disconnected`.
Node:test suites exist for pure logic (`tests/*.test.ts` via tsx).
**No API client exists** — `fetch`/`WebSocket` appear nowhere in
`src/`; all sessions/transcripts come from seeded `src/data/demoData.ts`.

**Backend available (POC07 crate, accepted evidence).** CP HTTP/WS
routes, bearer-token auth with expiry, SurrealDB journal
(`command_intent`, `durable_event`), Executor spool/ledger/IPC
(Option B), snapshot→replay→live streaming — all proven 16/16 in
POC07.2. The POC03 OpenCode spawn path also exists in that codebase.
**For E02 it is explicitly not wired into the slice**: the frontend
will not call spawn endpoints, and no native execution surface is
presented. The code's presence is foundation reuse for E03, not E02 scope.

**Missing for E02 (this package closes):** login/session auth (real,
H3); workspace registry + selection persistence (H2); agent-profile/
routing storage and API; executions/workspace **list** APIs scoped by
principal (POC07 has by-id/by-command only); frontend API client +
dev proxy; removal/quarantine of seeded sessions from normal operation.

## C. Proposed vertical slice — Personal Living Workspace Foundation

One complete scenario: **login → registered workspace → real profile →
honest empty workspace → reload persistence → logout revocation.**

- **Interaction sequence:** unauthenticated shell → login → workspace
  picker (registered only) → select (server-persisted) → profile/
  routing panel populated from DB → Communication/Multi-Agent show
  truthful empty states → reload restores selection+profile →
  logout revokes session (next request 401).
- **State/lifecycle:** auth session (anonymous → authenticated →
  expired/revoked/rotated); workspace registry entries
  (registered/active only within this slice); per-user selection
  (single current workspace); agent profile (revisioned row).
  No execution lifecycle is presented in E02 (E03).
- **Data displayed:** principal identity, workspace name + canonical
  path (as registered), selection state, profile display name +
  routing configuration JSON (read-only in this slice), profile
  revision, connection/auth state. Empty states where data does not exist.
- **Error/recovery behavior:** wrong credentials → generic 401 (no
  account enumeration); rate-limited login → 429 with retry guidance;
  expired/revoked session → forced re-login with notice; CP/DB down →
  honest DISCONNECTED/503 surface, no seeded fallback, no fake LIVE;
  traversal/symlink/outside-root registration attempts → 400/403 with
  no registry change.
- **Permission/authorization:** every workspace/profile/selection
  record is owner-scoped to the authenticated principal; cross-owner
  access is refused on HTTP and WS alike; anonymous access is refused
  everywhere except the login endpoint itself.

## D. Technical implementation

- **Placement:** promote the POC07 crate into `backend/` (Rust
  workspace with the existing server/executor binaries + shared lib)
  inside this repository. `poc/` artifacts remain frozen evidence and
  are not rewritten. Duplicate the tree; do not move/delete POC07.
- **Files/modules impacted:** new `backend/` (from POC07 crate);
  `backend/src/journal.rs` evolves into the persistence layer (schema
  + migrations + auth/workspace/profile repositories);
  `backend/src/bin/agent-hq-server.rs` gains auth/workspace/profile
  routes (execution routes retained in code but unused by the E02
  frontend); new `src/lib/api.ts` (fetch client with cookie
  credentials, CSRF header, WS status helper); `src/App.tsx`
  (auth gate + executions/workspace stores replacing seeded session
  data on real surfaces); `SessionNavigator`,
  `CommunicationWorkspace`, `OfficeFloorplan`, `InspectorPanel`
  prop-wiring only (no visual redesign); `vite.config.ts` dev proxy
  (`/api` HTTP + WS → CP).
- **Boundaries:** browser ↔ CP only. Executor IPC and SurrealDB are
  never browser-reachable. Frontend never submits filesystem paths:
  registration requests carry a **relative directory name** under the
  CP-configured root; the CP canonicalizes (root and candidate),
  rejects symlink escapes/traversal/outside-root, and stores the
  canonical path. No picker UI.
- **Streaming:** none required by the slice flow; the API client
  includes a WS connect helper used only for connection-state
  honesty (and ready for E03). No session events are displayed
  because no native sessions exist yet in E02.
- **Persistence (minimal schema, additive migrations):**
  `user_account` (principal unique, password_hash Argon2id,
  created_ms), `auth_session` (token_hash unique, principal,
  expires_ms, revoked, created_ms), `workspace` (id, owner_principal,
  name, canonical_path; unique (owner, canonical_path)),
  `user_workspace_selection` (principal unique, workspace_id,
  updated_ms), `agent_profile` (principal unique, display_name,
  routing_json, revision, provenance). Existing `command_intent` /
  `durable_event` tables unchanged. Migrations are an ordered,
  versioned list applied at CP startup (`schema_version` record),
  additive/idempotent, forward-only with documented rollback guidance
  (restore from backup), tested on the actual 4.0.2 engine.
- **Auth design (H3):** Argon2id via RustCrypto `argon2` crate
  (OWASP-parameter defaults, parameters recorded at implementation);
  opaque 32-byte random session tokens (only SHA-256 hash stored —
  `sha2` crate), delivered as `HttpOnly; Secure (configurable for
  dev); SameSite=Lax` cookie; mutations additionally require the
  custom CSRF header + Origin host match; sessions expire (24 h),
  rotate on login, revoke on logout; login rate limiting (per-IP +
  per-principal token bucket → 429). Initial owner provisioning: CP
  creates the account **only** from operator-supplied
  `AHQ_INITIAL_OWNER_PASSWORD` env on first boot when no user exists,
  hashing immediately and never persisting/logging the plaintext;
  no default credential exists in source or config files.
- **State ownership:** SurrealDB = users/sessions/workspaces/
  selections/profiles (this slice) + journal (existing); Executor
  ledger/spool = execution authority (untouched, unused by slice UI);
  frontend caches are derived and rebuilt from server responses.
- **Testing strategy:** backend integration tests in the POC07 style
  (real processes, SurrealDB binary staged by runbook) per ticket;
  frontend node:test unit tests for the API client (error mapping,
  selection persistence shape); one administrator-run browser
  walkthrough following §C as the E2E acceptance proof. Runtime
  claims require administrator-run output, as in all prior POCs.

## E. Acceptance criteria

Each criterion names its evidence class; **source existence alone
never counts as acceptance** — automated tests and the browser
walkthrough must produce the runtime evidence.

- **Authentication:** valid login succeeds (automated + walkthrough);
  stored credential is an Argon2id hash, never plaintext (DB row
  inspection in test); wrong password → generic 401; session
  validates server-side (cookie round-trip); expired and revoked
  sessions → 401 on next request; logout revokes (old cookie dead);
  CSRF header/origin enforcement and login rate limiting (429 after
  threshold) demonstrated by tests.
- **Workspace registry:** valid subdir under configured root registers
  and lists; outside-root, `..` traversal, and symlink-escape targets
  are rejected with no registry change; unregistered workspace cannot
  be selected (403); arbitrary absolute paths from the browser are
  impossible by API design (relative names only, canonicalized
  server-side).
- **Agent Profile & routing:** profile + routing load from SurrealDB
  (not fixtures), display name/routing/revision consistent after
  reload and CP restart; provenance field distinguishes
  provisioned-initial from edited values; no seeded profile is
  presented as actual configuration.
- **Frontend:** login/logout work; workspace list/selection come from
  the API; selection survives reload; Communication/Multi-Agent show
  honest empty states; **zero** seeded sessions/counters/activity in
  normal operation (grep-able + visual check); visual baseline
  (three floors, one-row HUD, dock, independent panel) unchanged.
- **Security:** anonymous requests → 401; cross-owner workspace/
  profile access → 403; revocation effective on the next request;
  no credential/token in browser storage (cookie is HttpOnly, JS
  cannot read it); no authz bypass via direct API calls (tests call
  raw HTTP, not only the UI).
- **Recovery:** CP restart mid-session keeps the logged-in user,
  selection, and profile (DB-backed); DB unavailable surfaces as
  honest error state, never seeded fallback.
- **Regression:** existing frontend tests/lint/build pass; backend
  POC07 suite still passes from `backend/`; A04–A09/POC01–03
  checksums unchanged; HEAD unchanged by implementation work until
  PM-authorized commits (separate decision, not this package).

## F. Implementation sequence

### E02-T1 — Backend promotion
- **Objective:** permanent backend home without behavior change.
- **Scope:** copy POC07 crate to `backend/`; workspace build; runbook
  path updates. **Exclusions:** no feature changes; OpenCode/fixture
  spawn surfaces remain code-present but are not wired to the E02 UI.
- **Dependencies:** none. **Owner:** Backend.
- **Steps:** copy → adjust crate paths/names → offline build →
  run POC07 streaming suite from new location.
- **Acceptance:** backend builds locked/offline; 16/16 tests pass;
  `poc/` artifacts byte-identical.
- **Tests/Evidence:** runbook Phase 1–2 output + checksums.
- **Stop:** any behavior delta needed → stop and report; do not patch
  POC07 sources in place.
- **Deliverable:** `backend/` tree + updated runbook.

### E02-T2 — Schema foundation & migrations
- **Objective:** minimal DB schema for slice (§D) with versioned,
  reproducible migrations on SurrealDB 4.0.2.
- **Scope:** migration runner + `schema_version`; tables for user,
  auth session, workspace, selection, agent profile; keep existing
  journal tables untouched. **Exclusions:** orgs/memberships, full
  domain model, destructive migrations.
- **Dependencies:** T1. **Owner:** Backend/DB.
- **Steps:** define ordered migrations → startup applies idempotently
  → isolation/authorization repository tests (unique constraints,
  owner scoping).
- **Acceptance:** fresh DB boots to current version; second boot is a
  no-op; evolving an older DB upgrades in place.
- **Tests/Evidence:** backend integration tests on staged SurrealDB.
- **Stop:** invariant cannot be enforced transactionally → stop for PM decision.
- **Deliverable:** migration code + tests.

### E02-T3 — Workspace registry
- **Objective:** H2 registry under one CP-configured root.
- **Scope:** register/list/select APIs; canonicalization, symlink and
  traversal rejection; owner scoping. **Exclusions:** picker UI,
  arbitrary paths, multi-root, filesystem browsing.
- **Dependencies:** T2 (+T4 identity for owner scoping; may sequence
  after T4). **Owner:** Backend.
- **Steps:** config root validation at startup → register endpoint
  (relative name only) → canonical/symlink checks → list/select endpoints.
- **Acceptance:** §E workspace criteria (automated tests incl.
  symlink-escape fixture).
- **Tests/Evidence:** backend tests with temp workspace trees.
- **Stop:** canonical boundary cannot be enforced on this platform → BLOCKED, report.
- **Deliverable:** registry API + tests.

### E02-T4 — Human authentication (H3)
- **Objective:** real initial-owner auth per §D.
- **Scope:** provisioning, Argon2id, opaque DB sessions, HttpOnly
  cookie, CSRF, expiry/rotation/revocation, rate limiting, login/logout.
  **Exclusions:** registration, invitations, SSO, passkeys, MFA,
  account administration.
- **Dependencies:** T2. **Owner:** Backend.
- **Steps:** user/session repositories → provisioning gate (env-only
  initial password, fail-closed without it) → cookie session
  middleware → rate limiter → logout/revoke endpoints.
- **Acceptance:** §E authentication criteria, incl. hash-at-rest and
  no-default-credential inspection.
- **Tests/Evidence:** backend tests (wrong password, expiry, revoke,
  rotation on re-login, 429 rate limit, CSRF rejection).
- **Stop:** secure provisioning impossible without embedding a secret → stop.
- **Deliverable:** auth module + tests.

### E02-T5 — List API & Agent Profile/routing
- **Objective:** principal-scoped read APIs the UI will consume.
- **Scope:** `GET /me`, `GET/POST /workspaces`, selection
  read/write, `GET /agent-profile`; profile row created at owner
  provisioning with explicit provenance. **Exclusions:** profile
  editor UI, executions list (no executions in slice), any native spawn.
- **Dependencies:** T3, T4. **Owner:** Backend.
- **Steps:** repository queries → routes behind auth middleware →
  cross-owner denial tests.
- **Acceptance:** data survives CP restart (DB-backed); cross-owner
  reads 403; no fixture data masquerading as configuration.
- **Tests/Evidence:** backend integration tests.
- **Stop:** profile shape needs product decisions beyond slice → keep
  read-only display of the stored JSON, stop expanding.
- **Deliverable:** routes + tests.

### E02-T6 — Frontend API client
- **Objective:** typed transport for auth/workspace/profile + honest
  connection state.
- **Scope:** `src/lib/api.ts` (cookie credentials, CSRF header,
  error mapping incl. 401/403/429/RESYNC-style states), Vite dev
  proxy, WS status helper (no session events consumed in slice).
  **Exclusions:** execution streaming UI, new state libraries.
- **Dependencies:** T5 contract frozen. **Owner:** Frontend.
- **Steps:** client + proxy → unit tests (error mapping, session
  expiry handling) → wire `App.tsx` auth gate.
- **Acceptance:** lint/test/build green; client never stores tokens
  in JS-accessible storage.
- **Tests/Evidence:** node:test unit tests + build output.
- **Stop:** contract gaps → fix backend contract (T5) first.
- **Deliverable:** api client + proxy config.

### E02-T7 — Living Workspace integration
- **Objective:** §C flow in the real UI with truthful states.
- **Scope:** login screen gate, workspace picker (registered only),
  profile/routing display in existing inspector surfaces, honest
  empty states in Communication/Multi-Agent, seeded sessions removed
  or quarantined from normal operation, logout. **Exclusions:** any
  native-execution surface, composer-to-agent flow, visual redesign.
- **Dependencies:** T6. **Owner:** Frontend.
- **Steps:** wire stores to API → empty/disconnected error states →
  seeded-data quarantine → responsive/reduced-motion check.
- **Acceptance:** §E frontend criteria in browser walkthrough.
- **Tests/Evidence:** unit tests + administrator browser walkthrough record.
- **Stop:** a surface needs fabricated data to look right → stop; empty state is the correct answer.
- **Deliverable:** integrated frontend.

### E02-T8 — Verification & hardening
- **Objective:** prove §E end-to-end and close residuals honestly.
- **Scope:** browser E2E walkthrough (login→select→reload→logout,
  traversal/CSRF/revoke spot checks), full regression (backend suite
  from `backend/`, frontend tests/lint/build), security review pass,
  docs update. **Exclusions:** new features, penetration-test scope
  beyond slice boundaries, production deployment.
- **Dependencies:** T7. **Owner:** QA (independent of implementer).
- **Steps:** execute walkthrough script → record evidence per criterion →
  fix-or-report findings (one directed round) → final report to PM.
- **Acceptance:** every §E criterion has named evidence or an honest BLOCKED/NOT RUN.
- **Tests/Evidence:** walkthrough log + test outputs + checksums.
- **Stop:** critical finding → stop and escalate; do not paper over with UI changes.
- **Deliverable:** verification report for PM acceptance.

Dependency order: T1 → T2 → (T3 ∥ T4) → T5 → T6 → T7 → T8.

## G. Exclusions

Not in E02 (later milestones, per roadmap): **E03** — OpenCode
process spawning, native session creation/message submission/resume,
native event streaming, transcript synchronization, native
cancellation, native lifecycle management, and model/provider
selection mechanics (H4 applies there). Also excluded: multi-user
accounts/organizations/teams and membership administration (E11),
public registration/invitations/SSO/passkeys/full MFA, full RBAC
administration, full Agent Profile editor, native skills execution
and Smart Agent Memory (E07), Self Improvement, Anti-Slop engine,
full Project Management / Agile / SDLC (E04+), multi-agent parallel
execution and consultation (E08/E09), production deployment,
Option A cgroup anchoring, and any filesystem picker. POC-07's
carried residuals that do not block this slice (distinct-UID
lifecycle, DB host-crash qualification) remain recorded residuals,
not E02 prerequisites.

## H. PM decisions applied (binding) — no open decisions remain

- **H1:** Native OpenCode execution is **rejected for E02** and remains
  E03 scope (all items in §G/E03 paragraph).
- **H2:** Workspace registration **approved** — single CP-configured
  root, canonical/symlink/traversal validation, registered-only
  selection, no picker, no browser-supplied paths.
- **H3:** Human authentication **approved with conditions** — real
  Argon2id + opaque DB sessions + HttpOnly/SameSite/CSRF + expiry/
  rotation/revocation + rate limiting + secure provisioning; no
  default or source-embedded credential; registration/SSO/passkeys/
  MFA/org-admin excluded.
- **H4:** Native-runtime-default model selection **approved as an E03
  decision** — no picker/override in E02; in E03 use authorized native
  configuration, record provider/model only from runtime evidence
  (else UNVERIFIED), never fabricate identity, never use paid
  inference API, paid fallback, or unofficial auth.

Remaining implementation details (initial-owner env var names, cookie
flags in dev vs prod, rate-limit numbers within the stated controls)
are implementer choices to be pinned in code/config at implementation
time, not PM decisions.

## Recommendation

**READY FOR FINAL PM ACCEPTANCE** of this work package. The slice is
the smallest truthful step from seeded demo to a real backend-backed
Living Workspace: it uses the proven POC07 backend almost wholesale,
adds only the identity/workspace/profile foundation the roadmap
assigns to E02, and leaves every native-execution capability to E03
where the roadmap places it. Implementation GO remains a separate PM
decision after acceptance of this package.
