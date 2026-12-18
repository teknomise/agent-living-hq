# AHQ-E01-A09.1 — Authenticated IPC Boundary Discovery

Status: read-only discovery. No source, configuration, dependency, socket, or
runtime experiment was performed for this document. Labels: **[SOURCE]** =
read from repository/verified POC source, **[RUNTIME]** = proven by an
accepted administrator-executed experiment on tmserver22, **[DOCS]** =
official documentation, **[INFERENCE]** = engineering conclusion from the
above, **[TO-VERIFY]** = must be proven by the A09.2 experiment.

## 1. Executive recommendation

Adopt a **line-delimited, length-prefixed JSON contract over a Unix domain
socket** between a separately-identified Control Plane process and Executor
process, with three independent gates before any spawn is reachable:

1. **OS boundary:** the socket lives in a directory owned by the Executor
   user and the dedicated `agent-hq-ipc` group with mode `0710`, and the
   socket file itself is owned by Executor:`agent-hq-ipc` mode `0660`.
   The Control Plane runs as a *different* OS user and is a member of
   `agent-hq-ipc`: group `x` on the directory lets it traverse (resolve the
   socket name) while group `w` is absent, so it cannot create, rename, or
   unlink entries there; group `rw` on the socket lets it connect and
   exchange bytes. Any local process outside that group can neither
   traverse nor connect. Executor is the sole socket provisioner and
   lifecycle owner (§4.1 gives the full permission analysis).
2. **Peer authentication:** on every connection the Executor reads
   `SO_PEERCRED` and requires uid == Control Plane uid, pid == the pid the
   Control Plane registered at startup (pinned together with its
   `/proc` starttime), and gid in the granted group. This authenticates
   *who connected*; it does not by itself authorize any command.
3. **Application authorization + validation:** a per-message schema with
   explicit `type`, `protocol_version`, `request_id`, `idempotency_key`,
   `session_id`, `workspace_id`, `execution_generation`, `deadline_ms`, and
   a closed command enum. The Executor re-validates workspace ownership,
   session existence, generation, and deadline at execution time, checks
   the idempotency ledger before spawning anything, and only then reaches
   the process supervisor. Every outcome is classified
   `REQUESTED ≠ RECEIVED ≠ ACCEPTED ≠ EXECUTING ≠ COMPLETED`; ACK means
   " durably recorded", never "done".

Rejected as the primary CP↔Executor transport: TCP loopback (no kernel peer
identity; port squatting/hostile local listeners; needs a second
cryptographic authentication layer to reach parity), and stdio piping
(ties lifecycle to one parent-child pair, cannot survive Control Plane
restart, no peer identity at all). Both remain useful *inside* each
component's own tests, not across the trust boundary.

## 2. Current architecture inventory

### 2.1 What the product documents already establish

- **[DOCS]** Master System Blueprint §2.2/2.3: modular monolith with
  **separate Control Plane and Executor executables**, separate OS
  identities, restricted IPC; Control Plane owns application state and
  authorization; Executor owns process observation/lifecycle, PTY, child
  process tree, resize, cancellation, cleanup, generation identity,
  resource limits, bounded buffers; Executor must not have database
  administration credentials or arbitrary host-root privilege; browser
  disconnect is not cancellation; Control Plane restart should not stop
  independent sessions; Executor restart/reboot requires reconciliation.
- **[DOCS]** Master System Blueprint §2.4A: registry tracks stable HQ
  session identity, native reference, owner, profile, execution binding,
  lifecycle, connection, freshness, active turn, runtime requests, last
  observation — as separate axes; persist command intent before dispatch;
  acknowledgement is not completion; uncertain delivery requires
  reconcile, not blind resend; native requests bind to request identity +
  generation + validity; no stale replay.
- **[DOCS]** Master Implementation Roadmap: POC-01 (E01) requires
  "authenticated IPC" as feasibility evidence; E02.08 (implementation
  phase) owns the Control Plane–Executor IPC work package: "Authenticated
  restricted contract, process identity and failures".
- **[DOCS]** Master Product Blueprint gate A09 is a *product acceptance
  gate* for local privacy/safety (no secret exposure, unapproved config
  change, cross-session access, unsafe lifecycle) — a different A09
  namespace from this AHQ-E01-A09 task series; no conflict found.

No A09 implementation definition exists yet that contradicts this
discovery; E02.08 is its future implementation home.

### 2.2 What actually exists in the repository today

- `poc/e01/a04-http/` — Axum `/healthz` on loopback TCP with a real TCP
  integration test. **[RUNTIME]** A04.2 PASS.
- `poc/e01/a05-websocket/` — Axum WebSocket echo over loopback TCP with a
  real client. **[RUNTIME]** A05.2 PASS.
- `poc/e01/a06-child-process/` — tokio direct-child lifecycle library
  (spawn/pid/try_wait/collect/ensure_reaped). **[RUNTIME]** A06.2 PASS.
- `poc/e01/a07-pty/` — PTY master/slave, interactive echo, resize observed
  inside child, bounded writer, cleanup. **[RUNTIME]** A07.2 + R01 PASS
  (with the recorded limitation that 64 KiB master writes do not block).
- `poc/e01/a08-process-tree/` — session-owned tree lifecycle: setsid
  spawn, `/proc` census, pidfd-verified signalling, cancellation state
  machine, four terminal predicates. **[RUNTIME]** A08.2 PASS (after three
  diagnosed syscall-marshalling corrections).

**Nothing else exists:** no Control Plane, no Executor daemon, no session
registry, no IPC transport, no authentication/authorization code, no
socket code, no persistence of execution intent. **[SOURCE]** Grep over
all POC sources finds listeners only in the A04/A05 loopback tests and
PTY/pipe IO; `UnixStream`/`SO_PEERCRED` occur nowhere.

### 2.3 Existing versus missing capability

| Capability after A08.2 | Status |
|---|---|
| Spawn/observe/kill/reap a direct child with bounded waits | **[RUNTIME]** proven (A06, A07) |
| PTY attach, interactive IO, resize visible to child | **[RUNTIME]** proven (A07) |
| Session-owned tree containment for cooperative descendants | **[RUNTIME]** proven (A08 T01–T12) |
| setsid escape recognized as outside containment | **[RUNTIME]** proven boundary (A08 T11) |
| Daemonized Executor accepting commands from another process | **missing** |
| Peer authentication of any kind | **missing** |
| Application authorization / workspace ownership checks | **missing** |
| Durable intent/idempotency ledger | **missing** |
| Event stream to a separate consumer process | **missing** (only in-process channels tested) |
| Restart/reconcile semantics for CP or Executor | **missing** (design only, §8) |

## 3. IPC transport comparison

| Criterion | Unix domain socket | TCP loopback | stdio pipes |
|---|---|---|---|
| Peer authentication | **Kernel-provided `SO_PEERCRED`** (pid/uid/gid of the connecting process, unforgeable by the peer) **[DOCS]** | None: any local process/user can connect; identity must be built cryptographically | None: the channel itself is the relationship; inheriting process is trusted by construction |
| OS user/group separation | Enforced by directory+socket permissions before connect | Port-based only; firewalling loopback per-user is not a thing | Implicit via fork inheritance only |
| Path replacement / symlink | Attack surface exists (socket path is a filesystem object); mitigated by the Executor-owned `0710` directory (CP has traversal only, no write → cannot create/replace/unlink the socket), post-bind inode/dev/owner verification, and refusal to bind through symlinked path components **[INFERENCE]** | Port squatting by another local process is the analogue; no filesystem mitigation | N/A |
| Framing | Stream: requires own length-prefix framing + max-frame enforcement | Stream: same requirement | Stream: same requirement |
| Correlation / streaming / backpressure | All application-level; needs bounded queues either way | All application-level | All application-level, plus single-consumer topology |
| Cancellation | Per-message deadline + disconnect semantics | Same | Same, but channel death == parent death |
| Restart survival | **Listener survives client restart**; Executor sessions unaffected by CP restart **[INFERENCE]** | Listener survives too | CP death closes the Executor's stdin — fatal to the restart requirement |
| pidfd note | Sockets have no pidfd concept; peer pid from SO_PEERCRED must be pinned with starttime against reuse | N/A | N/A |
| Operational complexity | Low: one socket path, systemd-style socket activation optional later | Low-medium: port allocation, loopback binding hygiene | Low for a pair, impossible for a service |

**Recommendation: Unix domain socket.** It is the only candidate that
provides an OS-enforced identity boundary *before* any byte of application
protocol is exchanged, that gives the Executor a listener independent of
the Control Plane's lifetime, and that keeps the attack surface confined
to local filesystem permissions an administrator can audit with `ls -l`.
Its known weaknesses (path replacement, same-uid processes, stale socket
files, PID reuse after SO_PEERCRED read) are each addressable by the
controls in §6 and must be — none is a reason to prefer a transport with
no kernel identity at all.

## 4. Trust boundary and component responsibilities

| Concern | Control Plane | Executor |
|---|---|---|
| Human authentication | **Owns** (login/session/revocation against the product identity system) | Never sees credentials |
| Authorization decisions | **Owns** (workspace/project ownership, who may run what where) | Re-checks a scoped grant token in every message; default deny |
| Command validation | Schema + policy at intake | Schema + registry membership + generation/deadline re-validation at execution |
| Request lifecycle & audit | **Owns** durable intent log, idempotency keys, event cursor | Owns execution facts (spawned pid/session, exits, IO) |
| Process spawning | **Never** spawns agent processes | **Only** component that spawns (tokio/PTY per A06–A08) |
| PTY & stdio of children | Never touches | Owns |
| Session registry (process truth) | Owns product identity → execution binding projection | Owns live process truth (pid/session/generation) |
| Cancellation & cleanup | Requests via IPC with deadline | Executes state machine from A08 |
| Resource enforcement | Admission policy (quotas, scheduling) | Mechanical enforcement (limits, bounded buffers, timeouts) |
| DB credentials | Product DB access stays in CP services | **None** — IPC messages carry no DB secrets; Executor is stateless w.r.t. product DB **[INFERENCE]** |

Hard rules carried from blueprints: no host-root privilege or DB admin
credential in the Executor **[DOCS]**; the CP must not treat "sent" as
"done" **[DOCS]**; browser disconnect never cancels a session **[DOCS]**.

### 4.1 Permission model (Linux, verified semantics)

**Final model.** Directory `/run/agent-hq-ipc/` (or administrator-chosen
equivalent): owner `agent-hq-executor`, group `agent-hq-ipc`, mode `0710`.
Socket `executor.sock` inside it: owner `agent-hq-executor`, group
`agent-hq-ipc`, mode `0660`. The Control Plane user `agent-hq-cp` is a
member of `agent-hq-ipc` only (supplementary group); the Executor user is
the group owner. Ancestor directories (e.g. `/run`) must be root-owned
`0755` so the path is traversable only via the designed `0710` step —
no world access anywhere on the path. **[DOCS/INFERENCE]**

Why each bit is what it is:

- **Directory `x` vs `w`:** directory *search* (`x`) permits resolving a
  known name inside it; directory *write* (`w`, with `x`) permits creating,
  renaming, and unlinking entries. Group `0710` grants traversal without
  write, so the CP can name the socket but cannot create, replace,
  rename, or unlink it — unlink in particular requires write+execute on
  the *directory*, which the CP lacks. (Sticky-bit tricks are irrelevant
  here, but `1771` would also protect Executor-owned entries without
  changing CP capabilities; `0710` suffices because the group has no `w`
  at all.)
- **Socket `rw` for group:** connecting to a Unix socket requires write
  permission on the socket file; reading replies requires read. Group
  `0660` is exactly connect+exchange for `agent-hq-ipc` members and
  nothing for anyone else. Others have no bits.
- **Owner-only provisioning:** because only the owning Executor user has
  `w` on the directory, only the Executor can bind, chmod, or unlink the
  socket. Socket lifecycle (create at startup on a verified-clean path,
  unlink on shutdown) therefore has exactly one authorized actor.
- **Umask:** `bind(2)` creates the socket with mode `0777 & ~umask`.
  Startup order is bind → `chown(group)` → `chmod(0660)` → verify
  (`stat`: owner, group, mode, inode/dev recorded) → only then listen.
  A permissive umask window therefore never coincides with an accepting
  listener. **[INFERENCE]**
- **Supplementary groups:** CP's effective identity for this boundary is
  (uid=agent-hq-cp, gid includes agent-hq-ipc). Peer checks (§4.2) use
  the kernel-supplied credentials from `SO_PEERCRED`, which report the
  peer's real uid/gid *and* pid at connect time — including supplementary
  group memberships in effect for that process. Nothing about the
  transport is granted by group membership alone beyond connectability;
  application authorization is a separate gate (§4.3).
- **Ancestors & symlinks:** every ancestor component of the socket path
  is traversed by the kernel at connect time; a symlinked ancestor
  redirecting into an attacker directory defeats the model. The settled
  provisioning rule is: Executor creates/verifies each path component at
  startup (owned by the right users, no symlink components, `lstat`
  before bind), and the CP's traversal only ever crosses components the
  administrator provisioned. Socket replacement by a third party
  additionally requires write access to the directory, which only the
  Executor has — an attacker who can write there has already compromised
  the Executor's trust domain (§6 TH13).

Negative assertions this model must satisfy (tested in A09.2, §9):
CP can connect; CP cannot unlink the socket; CP cannot replace/rename it;
a non-member cannot connect even knowing the path; a member cannot create
a *second* socket or file in the directory.

### 4.2 Trusted peer identity bootstrap

**Problem.** `SO_PEERCRED` reports who connected, but by itself it does
not say whose identity the Executor should *expect*. Trust-on-first-use,
first-connector-wins, self-declared roles, peer-controlled environment
variables, bare PID, and uid-only checks are all prohibited as sources of
truth for this boundary. **[INFERENCE]**

**Trusted source of truth:** the operating system's service manager
(systemd on the target Linux host). The Executor's expected Control Plane
identity is established **out of band by the administrator at provisioning
time**, never learned from a connecting process:

1. Dedicated OS users `agent-hq-cp` and `agent-hq-executor`; the CP runs
   **only** as the `agent-hq-cp` systemd service
   (`agent-hq-control-plane.service`, `User=agent-hq-cp`), which places
   its processes in that unit's cgroup (`/sys/fs/cgroup/system.slice/
   agent-hq-control-plane.service/`). No other workload runs under the
   CP uid.
2. The Executor's trusted configuration (provisioned by the administrator
   alongside the service units, not by any peer) records: expected CP uid,
   expected service unit/cgroup path, and the `agent-hq-ipc` group.
3. On each connection the Executor obtains `SO_PEERCRED` (pid, uid, gid),
   then verifies: uid == expected CP uid; `/proc/<pid>/cgroup` places the
   pid inside the CP service cgroup; `/proc/<pid>/stat` starttime is read
   and pinned for that connection's lifetime (pidfd may additionally pin
   the process identity where available, as in A08). The verification is
   repeated on reconnect and before sensitive operations — identity is
   never inherited across connections.
4. A restarted CP is a new process with a new pid/starttime and must
   authenticate afresh through the same checks; the old pin is discarded
   with the old connection. No identity is ever carried over by the
   Executor on trust.

**Same-UID attacker, decided explicitly:** a process running under the CP
uid but *outside* the CP service cgroup is rejected at peer authentication
(step 3 fails on cgroup membership). A process that has genuinely taken
over the CP service itself (running inside its cgroup under its uid) is
indistinguishable from the CP by any OS mechanism available here and is
therefore classified as **Control Plane compromise** (threat TH2), to be
bounded by authorization checks and resource caps — not papered over.
`SO_PEERCRED` cannot distinguish two processes that share the same OS
identity *and* trust boundary, and this design does not claim otherwise.
Per-message signing is deliberately **not** added to compensate: it would
introduce a key-custody problem (whose key, stored where, rotated by whom)
strictly harder than the OS-identity problem it would purport to solve;
if a future threat model requires origin authentication beyond the OS
boundary, signing must be designed then as its own item with an explicit
custody model. **[INFERENCE]**

### 4.3 The four gates are different things

| Gate | Question answered | Mechanism | Failure consequence |
|---|---|---|---|
| OS-level socket access | May this process even open a connection? | Directory/socket modes (§4.1) | `EACCES` at connect; no frame ever read |
| Peer authentication | Is the connected process the provisioned CP service? | SO_PEERCRED + uid + cgroup + starttime pin (§4.2) | Connection closed pre-protocol |
| Application authorization | May this authenticated CP ask for *this* workspace/session/command now? | Grant/deadline/generation checks (§5) | Rejected with classified error; supervisor untouched |
| Execution permission | May the supervisor spawn, given all of the above? | Idempotency ledger + state machine (§7) | No spawn; recorded outcome returned |

Neither gate below implies any gate above it, and passing an upper gate
never substitutes for a lower one. In particular group membership
(`agent-hq-ipc`) grants *transport access only* — it confers no right to
run commands; and a correctly authenticated CP still receives per-request
authorization checks on every message. **[INFERENCE]**

**POC-environment limitation (honest):** the A09.2 disposable-container
verification cannot instantiate real systemd services or host cgroups.
There, identity evidence reduces to distinct UIDs inside the container
plus peercred/starttime pinning, with cgroup-membership verification
recorded as **not verifiable in that environment** and carried as a
gating requirement for any non-POC deployment. No mock is presented as
equivalent runtime proof. **[TO-VERIFY in A09.2]**

## 5. Protocol contract (minimal)

Framing: 4-byte big-endian length + payload, hard cap per connection
(e.g. 1 MiB control messages; PTY/stream data travels as typed events,
never raw megabytes). One JSON object per frame (serde_json, as already
proven in A04 dev-dependency usage **[RUNTIME]**):

```jsonc
{
  "protocol_version": 1,
  "type": "SpawnRequest | CancelRequest | AttachRequest |
           ResizeRequest | QueryState | EventBatch | Ack | Error",
  "request_id": "uuid (CP-generated, unique per attempt)",
  "idempotency_key": "uuid (stable across retries of same intent)",
  "session_id": "hq-session-id",
  "workspace_id": "registered-workspace-id",
  "execution_generation": 3,
  "deadline_ms": 1700000000000,
  "payload": { /* closed per-type schema */ }
}
```

Lifecycle vocabulary (each transition is a separately logged event):

`REQUESTED → RECEIVED → ACCEPTED → DISPATCH_ATTEMPTED → EXECUTING →
COMPLETED`, plus the uncertainty states `UNKNOWN`, `RECONCILING`, and
`RECOVERED_OBSERVED` (§7).

- **REQUESTED** — CP persisted the intent (with idempotency key, payload
  hash, deadline) before first send.
- **RECEIVED** — Executor read and framed the message. Proves transport
  only; nothing has been authorized or spawned.
- **ACCEPTED** — peer authenticated (§4.2), application-authorized and
  validated (§5 schema), deduped against the ledger, spawn capacity
  available. ACK may cover RECEIVED and ACCEPTED; ACCEPTED still says
  nothing about execution.
- **DISPATCH_ATTEMPTED** — the Executor has **durably persisted** the
  transition *before* invoking spawn. This is the one-way door: exactly
  one dispatch attempt may ever exist per idempotency key, and no
  automatic retry may follow it. Persisting this before the spawn call
  is what makes crash-window recovery (§7) decidable.
- **EXECUTING** — entered only after spawn returned and the lifecycle
  metadata (pid, starttime, session/pgid identity, generation, and the
  §7.5 correlation anchor when Option A is in force) has been durably
  persisted. Carries those identifiers in every event.
- **COMPLETED** — the A08 terminal predicates were evaluated (direct
  reaped ∧ session empty ∧ IO workers joined, EOF reported separately).

ACK is not evidence of completion at any point; EXECUTING is not COMPLETED.
Uncertain delivery (disconnect after send, before ACK) leaves the intent
in REQUESTED on the CP side; recovery is a `QueryState` reconcile by
idempotency key — never a blind resend (§7).

**Contract: at-most-once automatic dispatch. Never exactly-once
execution.** A database transaction and an OS `fork/exec` are not atomic
together, so no ordering of "save then spawn" can promise both "never
spawn twice" and "always spawn exactly once" across a crash. Section 7
chooses the safe side deliberately: duplicates are impossible, losses
are possible and are reported honestly.

## 6. Threat model

| # | Threat | Surface / impact | Required defense | Evidence for A09.2 | Residual risk |
|---|---|---|---|---|---|
| TH1 | Unauthorized local process connects | Socket connect; must not reach spawn | `0710` dir (group `agent-hq-ipc` traverse-only) + `0660` socket + SO_PEERCRED uid/cgroup/starttime verification (§4.2); reject pre-protocol | T02/T03 negative tests | Same-uid **and inside the CP service cgroup** process is indistinguishable from CP by OS identity — classified as CP compromise (TH2), not an authentication bypass |
| TH2 | Compromised Control Plane | Fully authenticated peer | Scoped, expiring grants in messages; Executor resource caps; spawn allowlist per workspace; no shell strings (explicit exe+args only) | T13 (unauthorized command never reaches supervisor) | A trusted CP is trusted by design — caps bound the blast radius |
| TH3 | Compromised Executor | Hostile daemon with spawn rights | Minimal privilege (dedicated user, no DB creds, no setuid paths); spawn confined to registered workspaces/sessions; audit log of EXECUTING events | Code/config inspection + T05-shaped negative tests | Compromise = code execution as executor user; accepted boundary must be documented |
| TH4 | Wrong service identity (peercred uid matches, pid is stale/reused or process sits outside the CP service cgroup) | PID reuse after CP restart; same-uid impostor outside the service | Trusted identity provisioned out-of-band (§4.2): uid + CP service cgroup membership + pid/starttime pin per connection, re-verified before sensitive operations; pidfd pin where available | T03 (incl. same-uid-outside-cgroup case) | Residual window between checks is bounded by starttime equality and cgroup membership, both re-read per connection |
| TH5 | Replay of a captured valid request | Old frame re-sent later | Atomic idempotency ledger bound to (principal, key, payload hash) with UNIQUE claim (§7.1) + generation + deadline expiry; same payload returns recorded outcome, different payload rejected; never re-executes | T05/T11/T15 | Retention window bounds the guarantee (§7.6); beyond it a replay is a new request by definition |
| TH6 | Duplicate delivery (retry storms, concurrent duplicates) | CP retry after timeout; two workers racing one key | Single-writer/CAS claim — exactly one caller wins PREPARED→DISPATCH_ATTEMPTED (§7.1); losers return the winner's record | T05/T06/T15 | Correctness rests entirely on the storage primitive actually providing the claimed atomicity — proven in A09.2, not assumed |
| TH7 | Forged session/workspace ids | Guessed ids in payload | Registry membership check at Executor before spawn; ids are capabilities only within their workspace grant | T04 | ID enumerability inside the granting scope |
| TH8 | Command/path injection | Stringly-typed commands/paths | Closed command enum; explicit exe+argv; workspace path canonicalization + containment check by Executor | T13 | Misregistered workspace paths remain an admin-trust issue |
| TH9 | Oversized/malformed frames | Memory/CPU exhaustion, parser crashes | Length cap before allocation, streaming decode, frame validation, connection kill on violation | T07 | Parser implementation quality |
| TH10 | Timeout while actually executed / Executor crash inside the dispatch window | CP assumes failure, retries → double execution; or spawn happened with no persisted outcome | DISPATCH_ATTEMPTED persisted (fsynced, atomic claim §7.1) **before** spawn (§7.3); any post-claim crash window is one uncertain outcome at recovery time (§7.4): RECOVERED_OBSERVED only with verified live cgroup membership via the §7.5 anchor, otherwise UNKNOWN (incl. empty/missing anchor — never proof of non-execution); never a second spawn | T06/T18/T19/T24/T25 in §9 | A request can be lost pre-spawn or executed with unknown result; without an anchor the unknown is permanent by design |
| TH11 | Executor restart with live children | Orphaned trees, unknown state | Reconciliation protocol §8B: children survive in their sessions; new Executor adopts *observation* only via journaled identity or §7.5 anchor membership, never blind ownership; empty/missing anchor ⇒ UNKNOWN (not "never ran"); unknown ⇒ honest degraded state | T10/T24/T25 | Live-turn loss is possible — must be reported, not hidden |
| TH12 | CP restart mid-flight | Lost requests/events | Retained intent log + event cursor in CP store; re-auth + QueryState sweep on reconnect | T09/T11 | Events emitted while CP down need Executor-side retention bound |
| TH13 | Socket path replacement / symlink | Attacker plants socket in shared dir | Parent dir owned by Executor, `0710` (CP group has traverse only, no directory write → cannot create/replace/unlink); verify socket inode/dev/owner/mode after bind; refuse symlinked path components (§4.1) | T14 | An attacker who can write the directory already holds Executor-equivalent filesystem rights and is outside this defense |
| TH14 | Connection flooding / slow loris | FD/memory exhaustion | Connection cap, per-connection read deadlines, frame arrival timeouts, bounded queues | T07 variant + resource metrics §10 | Legit-volume bursts from a compromised CP (accepted, capped) |

Authentication (who the peer process is: kernel peercred + starttime pin),
authorization (what that peer may ask for: grant/workspace/deadline),
validation (schema/registry/generation checks), and execution permission
(spawn only after all three, inside the supervisor) are four separate
gates in that order; conflating the first with the rest is the failure
mode this design exists to prevent. **[INFERENCE]**

## 7. Crash consistency, atomic idempotency, and at-most-once dispatch

### 7.1 Atomic idempotency claim — the storage primitive is the contract

The idempotency guarantee below is only as strong as the storage
primitive that enforces it; prose ordering alone proves nothing.

- **Unique identity:** the ledger's primary key is the composite
  `(principal, idempotency_key)` under a database-level UNIQUE
  constraint (or an equivalent atomic primitive: a single-writer
  serialized log with compare-and-swap on that composite key). The
  payload hash is a **column of the same record**, written in the same
  transaction as the key — never in a second write.
- **Claim protocol:** inserting a new record for `(principal, key)` is
  the claim. Exactly one transaction can win the insert
  (unique-constraint serialization / CAS); concurrent duplicates observe
  the winner's committed record and re-read it. Two concurrent requests
  with the same key therefore **cannot both obtain dispatch
  authorization** — there is no check-then-act window in application
  code because the storage layer serializes the claim itself.
- Same key + same payload hash ⇒ return the existing record's state.
  Same key + different payload hash ⇒ reject as idempotency conflict,
  classified, no spawn. Same key from a different principal is a
  different record by construction (composite key).
- **The one-winner transition:** `PREPARED → DISPATCH_ATTEMPTED` is a
  conditional update (`UPDATE … SET state='DISPATCH_ATTEMPTED' WHERE
  principal=? AND key=? AND state='PREPARED'`) inside the same
  transaction discipline; exactly one caller transitions it. That
  transaction must be **committed and durable before the spawn syscall
  is invoked** (§7.3). After it, retries return recorded state forever
  and never re-enter the supervisor.
- Race coverage by construction: worker-vs-worker (unique claim +
  conditional transition), restart-vs-retry (the committed ledger is
  the only memory; a restarted Executor re-reads committed state and
  cannot re-claim), completion-vs-duplicate (a duplicate arriving
  after COMPLETED still hits the same record and returns it).
- **[TO-VERIFY]** The chosen storage must *demonstrate* these semantics
  under concurrent writers in A09.2 (test T15); until then this section
  is a contract to be proven, not a proven property. No exactly-once
  claim is made anywhere in this design.

### 7.2 State machine consistency — who may transition what, when

`PREPARED` is a **durable Executor-side state** (the persisted form of
ACCEPTED), not a CP-side concept and not a transient variable. CP-side
REQUESTED and wire-level RECEIVED are intentionally not Executor states.

| State | Meaning | Created by | Durable precondition to enter |
|---|---|---|---|
| RECEIVED (wire) | Frame read & framed; nothing validated yet | Executor connection handler | — (not persisted as ledger state) |
| ACCEPTED (wire ack) | Peer authenticated (§4.2), authorized, schema/registry/generation/deadline validated | Executor dispatcher | Validation complete; ledger claim then written as PREPARED |
| **PREPARED** | Intent durably recorded under `(principal, key, payload_hash)`; no dispatch yet | Executor dispatcher (single-writer claim, §7.1) | Claim transaction committed |
| **DISPATCH_ATTEMPTED** | The single permitted dispatch attempt has been claimed | Executor dispatcher (conditional transition, §7.1) | Transition committed **and fsynced before spawn** |
| **EXECUTING** | Spawn succeeded and identity persisted (pid, starttime, sid/pgid, generation, correlation anchor §7.5) | Executor supervisor | Identity record committed |
| **RECONCILING** | Post-crash/post-restart correlation in progress for a DISPATCH_ATTEMPTED intent without EXECUTING identity | Executor boot/recovery path | Recovery correlation attempted per §7.5 |
| **RECOVERED_OBSERVED** | A unique process was correlated to the intent via the anchor — observed only, **not** Owned (no handle, no reap rights) | Recovery path | Anchor correlation proof (§7.5); without it this state is unreachable |
| **UNKNOWN** | Dispatch may have happened; identity/outcome cannot be proven | Recovery path (default fail-closed) | Absence of correlation proof |
| **COMPLETED** | Terminal predicates evaluated and recorded | Executor supervisor | Reaped ∧ session-empty ∧ workers joined (§5) |

Only the Executor transitions ledger states; the CP can request
transitions (QueryState/cancel) but never writes them. Every transition
except RECEIVED requires its row above satisfied first.

### 7.3 Ordering: PREPARED and DISPATCH_ATTEMPTED precede spawn

1. Executor validates (§4.3 gates 1–3) and claims the ledger record in
   **PREPARED**.
2. **Anchor creation (Option A environments only; §7.5):** the Executor
   creates a unique per-execution cgroup, verifies its identity,
   ownership, and delegation, and only then persists the anchor
   reference. Kernel-object creation and the database transaction are
   **not atomic with each other** (§7.5) — this ruled order is what
   closes the gap deterministically instead of pretending otherwise.
3. Executor performs the conditional, durable, fsynced transition to
   **DISPATCH_ATTEMPTED** (§7.1), persisting the anchor reference in the
   same committed record.
4. Only then may the supervisor spawn **through the trusted launcher**,
   which joins its assigned cgroup **before** exec-ing the workload
   (§7.5). **Exactly one** dispatch attempt exists per
   `(principal, key)`; **no automatic retry** is permitted after
   DISPATCH_ATTEMPTED, in-process or after restart.
5. Executor verifies membership (readback of `cgroup.procs` contains
   the launcher pid) and only then permits workload execution to begin;
   membership verification failing aborts the dispatch as a failed
   attempt (state recorded, never silently retried).
6. After spawn returns, Executor persists pid, starttime, session/pgid
   identity, correlation anchor, and generation; only then does the
   state become EXECUTING.

### 7.4 Crash windows and recovery (the honest cases)

| Crash point | Durable truth | Recovery rule |
|---|---|---|
| Before PREPARED committed | Nothing durably claimed; **nothing was spawned by us** | Request may be claimed later under the same key (still inside the single-attempt budget) or expire by deadline; must never be reported as executed |
| After PREPARED committed, before DISPATCH_ATTEMPTED | Intent recorded; still no spawn by us | Same as above — still dispatchable exactly once, or expirable by deadline |
| After DISPATCH_ATTEMPTED committed — crash anywhere before EXECUTING persisted (before the spawn syscall, inside it, or after it returned but before identity persistence) | **Uncertain, by information available to the recovery runtime.** The ledger proves an attempt was claimed; it cannot prove whether the spawn syscall was ever invoked, because that fact lived only in the crashed process's memory. (Anything the *test harness* knows about where it injected the kill is harness knowledge, explicitly **not** runtime-available evidence, and recovery must not use it.) The two sub-cases are therefore indistinguishable at recovery time and are handled as one window. | **Never spawn again.** Enter `RECONCILING`: correlate **only** via the §7.5 anchor with verified live membership. Verified live member(s) ⇒ `RECOVERED_OBSERVED` (observed, **not** retroactively `Owned` — we hold no handle/reap rights; see §8B). Empty / missing / inaccessible / ambiguous anchor, or no anchor at all (Option B) ⇒ `UNKNOWN` / `RECONCILIATION_REQUIRED` — an empty anchor proves nothing about whether a spawn occurred (§7.5). A process found merely by census resemblance is **not** evidence of belonging to this request. If a process evidently already finished but no completion evidence exists, record exactly that — never fabricate an outcome. |
| After EXECUTING persisted | Full identity known | Normal A08 lifecycle reconciliation per §8B |

### 7.5 Recovery correlation: the anchor requirement (F01)

**The problem, precisely.** After a crash in the §7.4 third/fourth rows,
the Executor knows *that* it attempted a dispatch for
`(principal, key, payload)` but holds no pid. Searching `/proc` found
candidates by session id, workspace-journal resemblance, timing, or
command line **cannot prove** which process (if any) was spawned for
that request: several executions can be in flight, a finished process
leaves no census trace, an unrelated process can match every observable
resemblance, and the pid namespace offers no lookup from intent to
process. Census resemblance is archaeology, not correlation.
`RECOVERED_OBSERVED` therefore requires a **correlation anchor created
before spawn** that binds `(principal, key, generation)` to the spawn
in the kernel's own membership records — not to our memory.

**Option A — per-execution cgroup (systemd transient unit).**
For each dispatch the Executor creates a dedicated child cgroup
(e.g. via systemd transient unit `agent-hq-exec-<generation>.scope`,
or a delegated subtree directory
`<root>/<principal>/<key-derived-id>/` where delegation exists), so
that the cgroup acts as a pre-created ownership anchor whose identity
can be persisted before any workload exists.

**Exact creation order (no cross-domain atomicity is claimed):**

1. Create the unique per-execution cgroup.
2. Verify cgroup identity, ownership, and delegation (path, owner,
   writability of `cgroup.procs` by the Executor/launcher only — §7.5a).
3. Persist the anchor reference (cgroup path + creation identity) as
   part of the PREPARED record.
4. Durably commit DISPATCH_ATTEMPTED (§7.1, fsynced).
5. Spawn the **trusted launcher** (a minimal Executor-owned helper,
   never the workload itself).
6. The launcher joins its assigned cgroup **before** exec-ing the
   workload (write its own pid to the pre-created `cgroup.procs` in
   pre-exec, exactly the A08 `setsid` pattern — never a parent-side
   move of an already-running process, which is racy: between fork and
   the move the child may fork grandchildren outside, exec, exit, or
   be replaced, and there is no atomic spawn-into-cgroup primitive).
7. Verify membership (readback: launcher pid present in `cgroup.procs`,
   pinned by pid+starttime). Verification failure aborts the dispatch
   as a recorded failed attempt; it is never silently retried.
8. Only now is workload execution permitted; descendants are created
   already inside the anchor, and kernel membership propagates to them
   regardless of later `setsid`.

Kernel-object creation and the database commit in steps 1–4 are **not**
one atomic operation, and no ordering can make them so — a crash can
land between any two steps. The ordering above is nonetheless
*deterministic in its recovery*: a crash before step 4 leaves an
**orphan cgroup** (created, never referenced by a committed dispatch —
garbage-collectable by the boot sweep, §8B, and never evidence about
any request); a crash after step 4 leaves a **recovery anchor** bound
to the DISPATCH_ATTEMPTED record by its persisted path. There is no
automatic redispatch after DISPATCH_ATTEMPTED in any sub-case.

**What recovery may conclude from the anchor — and what it may not:**

- **Populated cgroup with verified membership** (pid present in
  `cgroup.procs`, starttime re-read and matched): proof that those
  processes are live members of this execution boundary ⇒
  `RECOVERED_OBSERVED` (observed only; still not `Owned` — §8B).
- **Empty cgroup**: proof only that **no live process is a member at
  inspection time**. It does **not** prove the workload never existed,
  never ran, or never completed — a workload that ran to completion,
  or died before membership, or was killed, all leave an empty cgroup.
- **Missing cgroup** (e.g. after host reboot, where cgroupfs is
  repopulated from scratch): proves nothing about pre-reboot history.
- **Inaccessible/ambiguous anchor** (permission, delegation lost,
  identity mismatch): proves nothing.

Therefore, with no exceptions:

`verified live membership → RECOVERED_OBSERVED`

`empty / missing / inaccessible / ambiguous → UNKNOWN`

An empty anchor is never evidence that a dispatch did not happen;
absence of a found process is never evidence that no spawn occurred.
The DISPATCH_ATTEMPTED ledger record remains the only durable proof
that an attempt was claimed, and recovery outcomes are bounded by
these two rules plus Option B below.

#### 7.5a Membership integrity — the workload must not be able to rewrite its own anchor

An anchor the workload can edit is not an anchor. The required
properties, and the mechanisms evaluated for each (all **[TO-VERIFY]**
on the target environment — none is asserted available in the POC
container):

| Property | Mechanism evaluated | Limits / verdict |
|---|---|---|
| Workload cannot move **itself out** of its execution cgroup | Kernel rule: a process can write only its own pid into a cgroup `cgroup.procs` it has write access to; moving out requires write access to the *destination* cgroup's `procs` file. With cgroup files owned `executor:agent-hq-ipc` mode `0660`/`0640`-style (Executor/launcher writable, workload user not in the write set), the workload cannot move at all — in or out. systemd transient units additionally own their scope cgroup under the manager, outside workload write reach. | Sound **iff** mode/ownership are actually provisioned that way; verify by readback in A09.2 (T23). A workload running as the Executor user itself voids this — spawn users must differ from the cgroup-admin user, or the launcher must drop privileges before exec (setuid-down) so the workload never holds write access. |
| Workload cannot pull a **foreign process in** | Same mechanism in the other direction: adding a pid requires write access to `cgroup.procs`; workload has none. Recovery additionally re-verifies each member's starttime and that the member's ancestry traces to the launcher (census parent chain recorded at spawn), so even a hypothetically inserted pid without matching lineage is treated as unattributed, never as owned. | Membership alone is necessary, not sufficient — recovery pins pid+starttime+ancestry. |
| Only the trusted launcher performs **initial placement** | Launcher is a separate minimal binary, spawned by the Executor, whose sole pre-exec action is the self-placement write; it then execs or forks the workload **after** membership is verified (step 7 of §7.5). The workload binary itself never receives a writable handle to any `cgroup.procs`. | The launcher is new trusted code (small, auditable); its existence is a deliberate cost of Option A. |
| No uncontrolled inheritance of control-file access | Control files are never opened by the workload; any fd the launcher holds is closed-or-sealed before exec (`O_CLOEXEC` on the placement write, explicit close after verification). Forked descendants inherit only what the workload itself opens as its own uid. | Inherited-fd audit is part of launcher review; `closefrom`-style hygiene at exec boundary. |
| Descendants created after placement stay inside | Kernel propagation: children are born in the parent's cgroup regardless of `setsid`/`setpgid` (membership is orthogonal to session/group). | This is the one property Option A has and process-group containment provably lacks (A08 T11 escape). |
| Recovery verifies identity before any signal | Enumerate `cgroup.procs`, re-read pid+starttime per member, require ancestry/session consistency with the journaled EXECUTING record, and only then consider even observation-level actions. **[INFERENCE]** | Any mismatch ⇒ ambiguous ⇒ `UNKNOWN` (never signal first, verify later — same rule as A08 pidfd procedure, applied to membership). |

Negative tests for every row are specified in §9 (T23–T25): attempted
self-extraction, attempted foreign insertion, and recovery against a
populated anchor whose membership was tampered with must all fail
closed. Until T23–T25 pass on the target environment, membership
integrity is a design requirement, not a proven property — and Option B
remains the operative fallback.

Costs and limits of A, stated plainly: it requires real cgroup v2
delegation (writable subtree + `cgroup.procs` write rights) and a
privilege model (Executor user must be delegated a subtree by systemd,
e.g. `Delegate=` on its unit); cgroup creation/teardown per execution
adds operational surface (empty-cgroup removal, `cgroup.kill` policy,
pressure from many transient units); and none of it exists in the
disposable POC container used for A03–A08. **[TO-VERIFY — availability
on the target host is a measurement for A09.2 planning, not assumed.]**

**Option B — fail-closed recovery (mandatory fallback).**
Where no pre-spawn anchor exists or cannot be proven: after any crash
inside the §7.4 attempt window, the state remains `UNKNOWN` (or
`RECONCILING → UNKNOWN`) **forever until a human/operator decision**;
no signal is ever sent to a process whose belonging is unproven; no
`RECOVERED_OBSERVED` claim is made; a census-found process is reported
as *unattributed*, never as the request's process. Recovery in this
mode is honest ignorance with a safe default: nothing is respawned,
nothing is signalled blindly, and the unknown is visible.

**Decision.** The primary design is **Option A where the environment
proves it** (delegated cgroup subtree available and the
child-self-placement race closed by pre-exec membership write), with
**Option B as the mandatory, non-optional fallback** whenever the
anchor cannot be created or verified — and Option B is the **only**
mode available in the current disposable POC container, which provides
no cgroup delegation. Concretely: A09.2 in the POC container must run
in Option B semantics and may only claim the A08-proven session
containment for processes spawned by the current Executor incarnation;
any `RECOVERED_OBSERVED` claim requires Option A proof on an
environment that provides it. This document does not assert cgroup or
systemd availability on tmserver22 beyond what a future measurement
shows. **[TO-VERIFY]**

| Criterion | A (per-exec cgroup) | B (fail-closed) |
|---|---|---|
| Containment | Kernel membership incl. setsid escapees | None beyond A08 session for live-owned trees |
| Recovery correlation | Exact (membership = proof) | None — UNKNOWN by design |
| Race before membership | Closed only via child-self-placement pre-exec | N/A (no claim made) |
| Privilege | Delegated subtree required | None |
| Complexity | High (provisioning, lifecycle, many units) | Low |
| POC-container availability | **Not available** — no delegation | Available |

### 7.6 Durability contract and idempotency retention (F03)

Three distinct crash classes, three distinct guarantees — never merged:

1. **Process crash consistency** (Executor process dies, host and storage
   live): recoverable *iff* every transition the design depends on was
   committed through the §7.1 atomic claim before its irreversible step.
   This is the class §7.2–7.4 are written for.
2. **Host/kernel crash consistency** (power loss, kernel panic): commits
   survive only to the extent the storage stack honored fsync ordering.
   The ledger commit protocol must therefore be: write record → fsync
   file → fsync containing directory (so the directory entry itself is
   durable) → only then invoke the irreversible step. A WAL-based store
   satisfies this by construction when configured for full fsync on
   commit; an append-log store must implement the same two-fsync order
   manually. Torn/partial last records on recovery are detected by
   checksum/length framing and truncated to the last complete record —
   corruption handling is part of the contract, not an afterthought;
   an unrecoverable journal stops the Executor fail-closed rather than
   guessing.
3. **Storage/device durability** (media lies about fsync, backup media
   diverges): **outside** what any application contract can guarantee.
   At-most-once is therefore explicitly **bounded**: it holds *for as
   long as the ledger's durable history is intact*. The deployment
   contract must state this bound in plain terms — no stronger claim is
   made for power-loss-with-lying-media or restore-from-stale-backup
   scenarios.

**Retention.** Idempotency records (at minimum: principal, key, payload
hash, state, outcome) are retained for a **minimum window** covering the
maximum plausible replay/retry horizon. The retention *parameters*
(duration of full records, duration of tombstones) are a **deployment
decision that must be fixed before production** and are an A09.2
acceptance gate — this design fixes the mechanism and the inequalities,
not the numbers: client retry horizon ≤ server retention window, always;
no client may be configured with retries that can outlive the records
that would dedupe them. After the full-record window, records compact
to **tombstones** (key + payload hash + terminal state, without
payload) retained for a strictly longer second window. An expired key
is **not** evidence that the old intent never executed: expiry means
only that the ledger no longer remembers it, and any reuse after
expiry is a *new* request requiring a fresh CP intent decision — never
a silent resurrection of the old one, and never cited as proof about
the old execution either way.

**Backup/restore and rollback.** Restoring the ledger from a backup
taken at time T rewinds history to T: keys claimed after T vanish, and
requests dispatched after T could be dispatched **again** under the
same key — at-most-once silently degrades to at-least-twice across the
restore boundary unless the rollback is made detectable. Therefore:
(a) every ledger store carries a monotonically increasing **restore
epoch / journal generation** recorded both inside the ledger and in an
externally-held counter (operator log, CP-side mirror, or monotonic
file outside the backup set); on boot the Executor compares them — a
mismatch (store epoch older than external epoch) proves rollback
occurred and forces the maintenance/reconciliation gate below;
(b) backup/restore is an operator action treated as a *known guarantee
boundary*: it is audit-recorded, and startup after any detected
rollback enters reconciliation for the whole affected range — every
key that may have dispatched after T is reported as "may have executed
before restore", with state UNKNOWN where the restored ledger cannot
prove otherwise; (c) wherever feasible the ledger is replicated
forward (append-only shipping) rather than restored backward-only;
(d) no mechanism in this design promotes a restored ledger to
full-history strength, and a restore older than the tombstone window
voids the at-most-once claim for the affected range in exactly those
terms. **[INFERENCE]**

### 7.7 Retry rules and acknowledged consequences

- A retry carrying the same idempotency key after DISPATCH_ATTEMPTED
  returns the recorded state (EXECUTING / UNKNOWN / RECOVERED_OBSERVED /
  RECONCILING) and **never** creates a second spawn.
- On timeout/disconnect with unknown CP-side outcome, CP issues
  `QueryState` with the same key and reconciles; only a definitive
  ledger answer of "never attempted" permits dispatching the still-
  PREPARED request, still under the same key.
- Acknowledged consequences of choosing at-most-once over exactly-once:
  (a) a request can be **lost before spawn** if the Executor crashes
  between PREPARED and DISPATCH_ATTEMPTED and its deadline passes;
  (b) a request can **already have executed with unknown result** if
  the crash lands between spawn and EXECUTING persistence (and, absent
  an Option-A anchor, that unknown is permanent by design, §7.5);
  (c) restore/rollback can void the guarantee for the affected window
  (§7.6). All three are surfaced as explicit states, never smoothed
  over. The system prefers a lost/unknown execution to a duplicated
  one, because a duplicate agent run can perform real, irreversible
  work twice while a lost request is merely re-issuable by a human
  decision. **[INFERENCE]**
- `RECEIVED ≠ ACCEPTED ≠ EXECUTING ≠ COMPLETED` at every layer of this
  section; an ACK at any stage is evidence only of the stage named.

## 8. Restart and recovery contract

### A. Control Plane restart — Executor and children keep running

1. Executor listener and sessions are untouched (separate process,
   separate user) **[INFERENCE from transport choice]**. 2. On reconnect,
the CP authenticates afresh under §4.2 (new pid/starttime pin, cgroup
membership re-read; the previous connection's identity is discarded,
never inherited), then `QueryState` for every non-terminal intent/
session in its log. 3. Event stream resumes from the CP's stored cursor;
Executor retains a bounded event journal per session for exactly this
resume window (bound is an A09.2 measurement, §10) and marks any gap
explicitly rather than replaying silently. 4. No command is resent
during reconciliation; the idempotency ledger (§7) is the only bridge,
and any intent already DISPATCH_ATTEMPTED is reconciled, never retried.
5. Browser disconnect is a UI event only — it never appears in this
protocol as cancellation **[DOCS]**.

### B. Executor restart

Observed facts constraining the design: children live in their own
sessions and are **not** killed by the death of a non-parent process
(A08 T03 proved orphans persist after root exit) **[RUNTIME]**; but the new
Executor instance holds no handles, no pidfds, and no wait rights over
pre-existing processes. Recovery is therefore *observation-first*:

1. Survivors are discoverable only if their onset was journaled (pid,
   sid, pgid, starttime, generation, workspace, correlation anchor) to
   durable storage — in the §7 ordering this means two distinct durable
   records: the pre-spawn DISPATCH_ATTEMPTED intent (including the §7.5
   anchor when Option A is in force), and the post-spawn EXECUTING
   identity. A crash between them is exactly the §7.4 window: with an
   anchor it reconciles to RECOVERED_OBSERVED, without one it is
   UNKNOWN by design (Option B) — census resemblance is never treated
   as correlation. Without both records, pre-restart sessions are
   unrecoverable beyond unattributed `/proc` observation, and that
   limitation must be reported as such. **[INFERENCE]**
2. On boot, Executor reconciles: for each journaled record, re-read
   `/proc` identity (pid+starttime+sid); live ⇒ state `RecoveredObserved`
   (we can see and signal via pidfd, but cannot reap — reaping rights
   died with the old parent; init will reap adopted orphans). Missing ⇒
   `Lost`. Mismatch ⇒ `Degraded/Unknown`, reported honestly.
3. Live turns in flight at restart are presumed lost for stream/PTY
   continuity (output buffers die with the old process) even if the
   child survives — blueprint already states Executor restart "may lose
   live turns" **[DOCS]**; reattachment is a separate tested capability,
   not an assumption.
4. Ownership is never retroactively fabricated: `RecoveredObserved` is
   not `Owned`; only processes spawned by the current Executor instance
   enter the A08 ownership state machine.

## 9. Test matrix (design only — nothing executed)

| Test | Fixture | Preconditions | Expected | Evidence | Timeout | Cleanup | Negative assertion |
|---|---|---|---|---|---|---|---|
| T01 authorized CP↔Executor | Both daemons, distinct users, socket in Executor-owned `0710` dir mode `0660` | CP grant registered; CP authenticated per §4.2 | Spawn→EXECUTING→COMPLETED with pid/session/generation recorded | IPC transcript, audit events | Spawn 10s | Cancel via protocol; workers joined | No ACK-as-completion anywhere in log |
| T02 unauthorized local process | Third user/process (not in `agent-hq-ipc`) connecting to socket | Socket `0660`, dir `0710` | Connect denied at kernel level (EACCES) or, if it connects, peercred check rejects pre-protocol; zero frames processed | Executor reject log | 5s | Disconnect | No spawn, no supervisor reach; non-member knowing the path gains nothing |
| T03 wrong peer identity | (a) Same uid, stale pid/starttime; (b) same uid but **outside** CP service cgroup | Registration pin stale / impostor outside service | Both rejected pre-protocol (uid alone never sufficient) | Reject reason codes (stale-pin vs cgroup-mismatch) | 5s | — | Stale/out-of-cgroup pid receives nothing |
| T03b socket permission negatives | Authenticated CP attempts unlink/rename/replace of the socket, and creation of a second entry in the directory | CP inside group, traversal only | All directory mutations denied by mode bits; socket identity (inode) unchanged | `ls -l` + inode before/after | 5s | — | CP can connect and exchange bytes, never administers the socket path |
| T04 invalid workspace/session | Valid peer, fabricated ids | — | Validation rejection, no spawn | Error classification INVALID_TARGET | 5s | — | Supervisor untouched (spawn counter 0) |
| T05 duplicate delivery | Same idempotency_key sent twice (also after reconnect); variant with same key but different payload hash | First executed | Same-payload repeat returns recorded outcome, spawn count stays 1; different-payload reuse rejected as idempotency conflict | Ledger entries (key, principal, payload hash, outcome) | 10s | Cancel once | No second process; conflict never reaches supervisor |
| T06 timeout no blind retry + crash window | (a) ACK delayed past CP deadline after executing; (b) Executor killed between DISPATCH_ATTEMPTED persistence and EXECUTING metadata persistence | Deterministic delay/kill hooks in test build only | (a) CP reconciles via QueryState, no resend, single execution. (b) After restart: state RECONCILING → RECOVERED_OBSERVED (unique process found) or UNKNOWN (not found/ambiguous); **no second spawn ever** | QueryState transcript; ledger fsync ordering evidence; post-restart state records | Deadline 2s test; reconciliation 15s | Cancel/reconcile cleanup | Spawn count == 1 / 0 in (a)/(b) respectively; no fabricated completion |
| T07 oversized/malformed | Frames: >cap length, truncated, bad JSON, unknown type | — | Connection terminated, daemon alive, no spawn | Error codes | 5s | New connection works | Daemon survives; memory bounded |
| T08 partial/disconnect | Half-frame then drop; drop mid-event-batch | — | Remainder discarded safely; session unaffected | Log + session probe | 5s | Cancel session | No phantom events |
| T09 CP restart | Session running under Executor; kill+restart CP | Executor untouched | Fresh §4.2 authentication (new pid/starttime pin; old identity discarded) + reconcile; session continues; no respawn | Pid/generation continuity; re-auth transcript | 15s | Cancel | Spawn count unchanged; no inherited prior-connection identity |
| T10 Executor restart | Child tree running; kill+restart Executor | DISPATCH_ATTEMPTED + EXECUTING journal records | Reconciliation: live⇒RECOVERED_OBSERVED, gone⇒Lost, ambiguous⇒UNKNOWN; no fabricated ownership | Census diff vs journal | 15s | Kill survivors via test pidfd cleanup (documented as recovery, not ownership) | No wait() attempted on non-children |
| T11 event replay/dedupe | Events emitted during CP outage, then resume from cursor | Bounded journal | Exactly-once application at CP; gap (if any) explicitly marked | Seq continuity log | 15s | — | No duplicate application |
| T12 concurrent sessions | 3 sessions spawning/cancelling in parallel | Distinct workspaces | No cross-talk: events/pids/sessions strictly partitioned | Per-session transcripts | 30s | Cancel all | Zero cross-session artifacts |
| T13 unauthorized command | Valid peer sends disallowed command enum / shell string | Grant scope limited | Rejected at validation; supervisor spawn counter 0 | Reject log | 5s | — | Supervisor never invoked |
| T14 socket replacement | Attacker pre-plants socket/symlink at path in shared dir scenario | Dir permissions relaxed for the test only | Executor refuses to bind/trust replaced path (inode/owner/mode verification per §4.1) | Bind-refusal log | 5s | Restore secured dir (`0710`/`0660` model) | No connection accepted via planted socket; CP cannot perform the planting itself (T03b) |
| T15 concurrent duplicate claim | Two workers (and two Executor threads) submit identical `(principal, key, hash)` simultaneously; repeat with same key, different hash | Ledger store under test with its real atomic primitive | Exactly one DISPATCH_ATTEMPTED winner; loser returns winner's record; spawn count == 1; conflicting-hash variant rejected without spawn | Ledger dump + spawn counter | 10s | Cancel once | No double dispatch authorization under any interleaving |
| T16 crash before PREPARED | Kill Executor after RECEIVED, before claim commit (deterministic hook) | CP intent persisted | After restart: no record ⇒ request never claimed; CP may dispatch later under same key or let it expire; never reported executed | Ledger absence + state records | 15s | — | No spawn, no fabricated outcome |
| T17 crash after PREPARED | Kill Executor after PREPARED commit, before DISPATCH_ATTEMPTED | Ledger shows PREPARED | Restart: still dispatchable exactly once or expirable; spawn count ≤ 1 | Ledger state before/after | 15s | Cancel or expire | No double claim across restart |
| T18 crash after DISPATCH_ATTEMPTED, before spawn | Kill Executor in the window after the fsynced transition, spawn hook asserts not yet invoked | Ledger shows DISPATCH_ATTEMPTED | No respawn; RECONCILING→UNKNOWN (Option B in POC container) | Ledger + census (no process) | 15s | — | Spawn count == 0; state never pretends EXECUTING |
| T19 crash after spawn, before metadata | Kill Executor after spawn returns, before EXECUTING identity persists | Ledger shows DISPATCH_ATTEMPTED; child alive in its session | Option B (POC): UNKNOWN, no signal to census-found process, no RECOVERED_OBSERVED claim. Option A (only where cgroup delegation proven): RECOVERED_OBSERVED via anchor membership | Transcript + census + state records | 15s | Harness cleanup of the orphan via test pidfd (documented as recovery, not ownership) | No second spawn; census resemblance never upgraded to correlation |
| T20 corrupt/incomplete journal | Truncate/ corrupt the ledger tail record, restart Executor | Storage fault injection at test level | Torn tail detected by framing/checksum and truncated to last complete record; if unrecoverable, Executor refuses to start fail-closed | Boot log + ledger state | 15s | Restore secured store | No guessed state; no dispatch on corrupt ledger |
| T21 backup rollback | Dispatch executed, restore ledger from pre-dispatch backup, resubmit same key | Operator restore procedure | Guarantee boundary demonstrated: key re-dispatches (documented degradation); affected range reported as "may have executed before restore" | Audit of restore event + reports | 15s | Operator reconciliation | At-most-once explicitly void for the rolled-back range — surfaced, not hidden |
| T22 retention expiry & tombstone | Advance clock/simulate record age beyond retention, resubmit expired key | Test clock control | Within window: recorded outcome returned. Past tombstone retention: treated as new request only via fresh CP intent decision, never silent resurrection | Ledger states across boundary | 15s | — | No execution from an expired key without a new intent |
| T23 empty cgroup after completion / failed-before-membership | (a) Workload ran to completion inside its anchor cgroup, then recovery inspects it. (b) Launcher died before joining, anchor empty from birth | Option A environment (delegated cgroup) | (a) Empty anchor ⇒ UNKNOWN about execution history — **never** "never spawned"; completion claims come only from journaled EXECUTING records. (b) Empty anchor + DISPATCH_ATTEMPTED ⇒ UNKNOWN, no redispatch | cgroup.procs snapshots + ledger states | 15s | Remove test cgroups | Empty anchor is never reported as proof of non-execution |
| T24 missing cgroup after reboot | Simulate post-reboot cgroupfs: anchor path absent entirely, DISPATCH_ATTEMPTED record present | Environment reset hook (test-level) | UNKNOWN / RECONCILIATION_REQUIRED; missing anchor proves nothing about pre-reboot execution; no signal sent to any census-found process | Boot/recovery log | 15s | — | Absence is never upgraded to "never ran" |
| T25 recovery with populated cgroup | Crash Executor after launcher placement+verification, before EXECUTING persistence completes; restart Executor | Option A environment | RECOVERED_OBSERVED via verified live membership (pid+starttime+ancestry pinned); no Owned claim, no reap attempt | Membership readback + census | 15s | Harness cleanup of survivors (documented as recovery, not ownership) | Membership tamper/mismatch in the same test ⇒ UNKNOWN, never signalled |
| T26 workload attempts self-extraction | Workload (running as workload uid) tries to write its pid to a foreign cgroup / its own `setpgid`+`setsid` escape | Membership integrity per §7.5a | Self-move denied by mode bits (no write access); setsid escape is the known boundary — process remains *detected* via anchor membership (cgroup survives setsid) and the run's containment claim is stated accordingly | Attempt logs + membership readback | 15s | Cancel via anchor | Workload never gains cgroup write access; extraction success = FAIL of the design claim |
| T27 workload attempts foreign insertion | Workload tries to write a sentinel pid into its execution cgroup `cgroup.procs` | Sentinel in its own session/cgroup | Write denied (no write access); sentinel untouched; recovery census shows sentinel outside the anchor | Permission errors + sentinel identity check | 15s | Sentinel cleanup separately | Foreign process never enters the anchor by workload action |

## 10. Resource considerations (to be measured, not guessed)

No capacity numbers are claimed here **[TO-VERIFY]**. A09.2 must measure,
per connection and per session: resident memory of framed-but-unprocessed
bytes under cap, event journal growth rate and retention bound, fd count
under concurrent sessions, CPU cost of peercred+census per message, and
recovery time for T09/T10 sweeps at the roadmap's candidate scale (6
concurrent sessions first slice **[DOCS]**). Design bounds to enforce from
day one (values set by measurement, mechanisms fixed now): max frame size,
max queued frames per connection, max journal bytes per session with
explicit gap-marking on overflow, max concurrent sessions per workspace
grant, and read/write deadlines on every socket operation (a slow consumer
must degrade to dropped-events-with-gap-markers, never to unbounded memory
or a blocked Executor).

## 11. Recommended architecture

Two processes, one socket, four gates:

```
Browser ──HTTPS/WSS──▶ agent-hq-server (Control Plane, user cp)
                          │  intent log + idempotency ledger (CP side)
                          │  SO_PEERCRED-authenticated UDS, framed JSON
                          ▼
                       agent-hq-executor (user executor, no DB creds)
                          │  validation → supervisor (A08 OwnedSession)
                          ▼
                       native CLIs in isolated workspaces (PTY/pipes)
```

The Executor is a thin, auditable shell around the already-proven
A06/A07/A08 mechanisms: session census, pidfd signalling, cancellation
state machine, bounded IO. It adds exactly four things: a UDS listener
with peercred gate, a schema-validating dispatcher, a durable-enough
execution journal for reconciliation, and an event publisher with
per-session sequence numbers. Everything else stays where blueprints put
it. **[INFERENCE]**

## 12. Unresolved decisions

Decided by this revision (no longer open): permission model `0710`/`0660`
with dedicated `agent-hq-ipc` group and Executor-only provisioning (§4.1);
trusted identity bootstrap via provisioned service identity + cgroup +
starttime pinning (§4.2); at-most-once dispatch with durable
DISPATCH_ATTEMPTED before spawn (§7); same-uid-outside-cgroup rejection
with same-service compromise handled as TH2 — no per-message signing
added to paper over OS identity (§4.2); atomic idempotency claim via
composite unique key + conditional transition (§7.1); durability
contract in three crash classes with fsync ordering and bounded
retention claims (§7.6); recovery correlation requires a pre-spawn
anchor (Option A cgroup) with fail-closed UNKNOWN (Option B) as the
mandatory fallback (§7.5).

Still open (genuinely undecided, to be settled in A09.2 planning or by PM):

1. Idempotency/journal store location for the Executor (CP-mediated
   writes vs a small Executor-owned append log with CP replication) —
   affects T10 recovery fidelity; durability *semantics* (fsync before
   spawn) are decided in §7, the storage technology is not.
2. Event journal retention bounds when CP is down (bytes and seconds) —
   must be measured (§10), not guessed.
3. Whether the Executor ever needs pidfd-based signalling for
   recovered-observed processes from a previous incarnation (legal per
   kernel permissions, but ownership semantics differ from OwnedSession).
4. Socket directory provisioning mechanics in production (systemd
   tmpfiles vs Executor self-provisioning at startup) and socket-activation
   use — the *permission model* they must produce is decided in §4.1; the
   provisioning mechanism is not.
5. POC-environment identity evidence: disposable containers cannot
   instantiate systemd services/cgroups, so cgroup-membership verification
   is a gating requirement for any non-POC deployment and remains
   **[TO-VERIFY]** outside the POC (§4.2).
6. Retention parameters (full-record window, tombstone window) as numeric
   deployment values, and the external restore-epoch counter's custody
   (§7.6) — must be fixed before production and are an A09.2 acceptance
   gate; the mechanisms and inequalities are decided, the numbers are
   not.
7. Membership-integrity mechanisms of §7.5a (cgroup file modes/ownership,
   launcher privilege drop before exec, fd hygiene) on the target
   environment — design requirement recorded; each mechanism must be
   proven by T23–T27 where Option A is claimed, and remains unproven
   until then.

## 13. Implementation dependencies

[INFERENCE] A09.2 implementation, when authorized, needs: the proven
A08 crate as the supervisor core; a direct `libc` pin (already proven in
A08.2 for pidfd) for `socket/bind/listen/accept4` + `getsockopt(SO_PEERCRED)`
+ `poll`, or tokio's UnixStream plus `getsockopt` via the same direct pin;
serde_json for framing (already in-tree in A04 dev-deps). No new transport
stack, no RPC framework, no TLS anywhere in this boundary (the kernel
socket *is* the boundary). Native runtime tests (OpenCode/Claude/Codex
through the Executor) remain separate POC-03/04/05 work and are not
dependencies of the IPC proof itself.

## 14. Acceptance criteria for A09.2 (proposed)

1. T01–T14 (+T03b) executed against real separate processes with distinct
   OS users; every negative test asserts the supervisor was never reached.
2. Permission model verified live: CP connects through the `0710`
   directory/`0660` socket as group member, cannot unlink/replace/create
   (T03b), and non-members cannot connect (T02).
3. Peercred rejection paths verified for wrong uid, wrong pid, stale
   starttime, and same-uid-outside-service-cgroup impostors (T02/T03);
   CP restart forces fresh authentication with a new pin (T09).
4. Duplicate/uncertain/crash-window delivery proven at-most-once
   (T05/T06/T15–T19 incl. every §7.4 crash window) with ledger evidence;
   atomic-claim semantics under concurrency demonstrated by the chosen
   storage primitive (unique constraint / CAS), and fsync-before-spawn
   ordering demonstrated, not assumed.
5. Recovery correlation: in the POC container (no cgroup delegation)
   Option B is exercised — crash windows land in UNKNOWN with no
   signalling of unattributed processes and no RECOVERED_OBSERVED claim;
   Option A is claimed only on an environment that proves delegation,
   child-self-placement-before-descendants, and membership recovery.
6. Durability boundaries exercised: corrupt/torn journal handling
   (T20), backup-rollback degradation surfaced (T21), and retention/
   tombstone behaviour at the expiry boundary (T22).
7. CP-restart continuity proven without respawn (T09); Executor-restart
   reconciliation proven without fabricated ownership (T10).
8. Frame abuse handled within measured bounds (T07/T08; §10 metrics
   recorded).
9. Socket planting refused (T14).
10. Session/event isolation under concurrency (T12).
11. Full cleanup: no leftover processes, sockets, or journals outside the
    declared experiment resources; checksums of A04–A08 unchanged.
12. Anchor semantics proven as specified: empty/missing anchor after
    completion, after pre-membership failure, and after simulated reboot
    all yield UNKNOWN — never "never spawned" (T23/T24); populated-anchor
    recovery yields RECOVERED_OBSERVED only with verified membership
    (T25); workload self-extraction and foreign insertion attempts fail
    closed (T26/T27). In the POC container (no delegation) these run in
    Option B semantics and the Option A claims remain gated, not waived.
