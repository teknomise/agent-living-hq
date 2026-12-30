# Agent HQ Backend (E02 foundation)

Rust Control Plane + Executor promoted from the accepted POC07 crate
(`poc/e01/poc-07-streaming-recovery/`), extended with E02 foundation:

- SurrealDB-backed command intent + durable event journal (POC07),
  plus E02 tables: `user_account`, `auth_session`, `workspace`,
  `user_workspace_selection`, `agent_profile`, `schema_version`
  (versioned, idempotent migrations at CP startup).
- Human auth (H3): Argon2id password hashing, opaque session tokens
  (only SHA-256 hash stored), HttpOnly cookie, SameSite=Lax, CSRF
  header + Origin check on cookie-authenticated mutations, 24 h
  expiry, rotation on login, revocation on logout, login rate
  limiting (5 failures / 60 s per IP+principal → 429).
- Workspace registry (H2): one CP-configured root
  (`AHQ_WORKSPACE_ROOT`); registration takes a single relative
  directory name, canonicalizes server-side, and rejects traversal,
  symlink escapes, and outside-root paths. Browsers send workspace
  IDs only, never filesystem paths.
- Agent Profile/routing: read-only API over the provisioned profile
  row (`provenance` distinguishes initial provisioning).

## Session registry (E04.01, schema v7)

`agent_session` / `execution_attempt` (E03) are the persistent session registry. Every
migration is additive, idempotent and runs at each CP start (history: R2C below):

- identities kept apart: agent profile (`profile_principal`/`profile_revision`), HQ session
  (`sid`), native runtime session (`native_session_id`), execution attempt (`attempt_id`),
  Executor process (`execution_attempt.executor_instance_id`, R2B below; `executor_epoch` is only
  the ledger's rollback marker, not an instance) and workspace (`workspace_id`);
- typed state (`src/session_state.rs`): execution state (`status`), connection state
  (`connection_state`, `last_observed_ms`) and freshness (derived on read, never stored); every
  write goes through the state machine and is conditional on the validated state;
- `session_active_attempt` (unique on `sid`) is created with the attempt and released in the same
  transaction as the attempt's ended phase (COMPLETED/FAILED/CANCELLED) — and only when terminal
  evidence matched the attempt (R2A, below);
- the session, its first attempt and the claim are registered in one transaction
  (`register_session`).

### Cancellation safety and active-claim integrity (R2A, schema v5)

- **Unresolved is not ended.** `UNKNOWN` and `CANCEL_UNVERIFIED` keep the claim, never set
  `ended_ms`, stay in `list_open_attempts`, and cannot be followed by a new attempt. The phase, not
  `ended_ms`, decides. `open_attempt` also refuses (inside its transaction) when ANY attempt of the
  session is unresolved, so a missing claim row in inconsistent data is never permission.
  A session cannot settle (completed/failed/cancelled) next to an unresolved attempt.
- **Terminal evidence (F8).** `attempt_update` writes COMPLETED/FAILED/CANCELLED only with
  `TerminalEvidence` (`session_state.rs`) that matches the attempt row (command id, Executor
  session) and proves the end: a report that proves every tracked process stopped (R4, below;
  required for COMPLETED, FAILED and CANCELLED alike), a refusal code issued before any process
  exists (`FORBIDDEN`/`REVOKED`/`INVALID_REQUEST`/`NOT_SPAWNED`), or authoritative ledger absence after a
  30 s window with no Executor session ever recorded (both "never ran" → FAILED). Anything else is
  rejected (`EVIDENCE_REJECTED`) and the attempt stays unresolved. Ambiguous refusals (ledger
  error, lost ACK) stay `UNKNOWN` until the ledger resolves them. The reason is kept in
  `report_json.terminal_evidence`.
- **Resolution path.** `CANCEL_UNVERIFIED` resolves only to `CANCELLED`, by repeating the cancel
  once the Executor can prove the boundary empty. There is no force-release / force-retry.
- **Partial containment (F9).** Replaced by the tracking of R4, below. A survivor makes the report
  `EscapeDetected`; nothing is killed that is not provably owned. This environment runs with
  `POC01_ALLOW_UNVERIFIED_CGROUP=1`, so a clean report never means "cgroup empty".
- **Migration v5** (also repairs databases that already recorded v4; idempotent): unresolved
  attempts regain the claim; a contradictory `ended_ms` on them is cleared (old value kept in
  `legacy_ended_ms`); a claim of an ended attempt is released; a claim pointing elsewhere is never
  swapped. Every contradiction is written once to `registry_diagnostic` and shown as
  `diagnostics` on the session; nothing is deleted.
- API: attempt `terminal=false`, `blocks_new_execution`, `stop_verified`, `note`; session
  `identity.new_execution_blocked`; cancel response `cancellation.{stop_requested,
  stop_verified, new_execution_blocked}`; a follow-up on an unresolved session → 409
  `ATTEMPT_UNRESOLVED`.

No native execution is exposed by the E02 frontend. The Executor's
fixture/opencode spawn paths remain backend code from POC01/POC03/POC07
for regression and E03 reuse; they are not wired into the E02 UI.

### Executor identity and transaction integrity (R2B, schema v6)

**Executor identity (F2).** Every Executor boot draws a random `executor_instance_id`
(`exi-` + 128 bits); it is constant while the process lives. `ledger_epoch` keeps its one job:
detecting a restored/rolled-back ledger. It normally survives a restart, so it cannot tell two
Executor processes apart. Every Executor answer names the instance that answers
(`executor_instance_id`); answers about an execution also name the instance that spawned it
(`spawn_instance_id`, from the ledger). An attempt is bound to its spawning instance once.
Attempts and ledger records from before R2B have no id: that reads as *unknown* and is never
derived from PID, time, epoch or session id. A successor instance may only report `UNKNOWN` or
`RECONCILED_RUNNING` for an attempt it did not spawn; full recovery is E04.02/E04.09.

**One versioned aggregate (F3, F4, F10).** A session, its attempts and its claim change together
under `agent_session.registry_rev`. Every write loads them, decides in Rust, and commits one
transaction that first checks and advances the revision; a lost race is re-decided on fresh data.
The session's execution state is a projection of the claim holder's attempt (else the latest
attempt), never an independent write. Each report names its attempt. Non-terminal reports also
carry the revision read *before* asking the Executor and are dropped (`STALE_REPORT`) when
anything newer was written, even if the state value is the same.

| Attempt phase | May move to |
|---|---|
| `REQUESTED` | any other phase |
| `EXECUTING`, `UNKNOWN` | any except `REQUESTED` |
| `RUNNING`, `RECONCILED_RUNNING` | any except `REQUESTED`, `EXECUTING` |
| `CANCEL_UNVERIFIED` | `CANCELLED` (with evidence) only |
| `COMPLETED`, `FAILED`, `CANCELLED` | nothing (final) |

| Session status | May move to |
|---|---|
| `created`, `starting`, `unknown` | any except `created` |
| `running` | any except `created`, `starting` |
| `completed`, `failed`, `cancelled` | `starting`, only inside the open-attempt transaction |
| `cancel_unverified` | `cancelled` only |

Ended phases still need R2A terminal evidence. Connection state and freshness are separate and
never change the execution state.

| Transaction | Written together | External effect |
|---|---|---|
| A register | session, first attempt, claim | dispatch, after commit |
| B follow-up open | attempt, claim, session `starting` | dispatch, after commit |
| C report / terminal | attempt phase + evidence, session projection, claim release | Executor asked before; none inside |
| D dispatch ack | Executor session, instance, epoch, spawn count, phase, projection | spawn happened before |

If D cannot be stored, the process may be running: the claim stays, no second dispatch is made,
and the watcher (or startup reconciliation) settles the attempt from the Executor ledger by
command id. `open_attempt` refuses a missing session and any attempt number other than latest + 1
(409 `REGISTRY_CONFLICT`).

**Migration v6** is additive and idempotent: it adds the optional instance field and re-projects
sessions left half-updated by the older two-step writes (`session_state_resynced` in
`registry_diagnostic`; a claim that points at another session's attempt is reported as
`foreign_claim`, not repaired by guessing).

**API:** attempts expose `executor_instance_id` (`null` = unknown), sessions
`identity.executor.instance_id`; new 409 code `STALE_REPORT`; cancel answers 409 `NOT_RUNNING` if
the attempt ended in the meantime.

Since E04.06 "in progress" and "never dispatched" are told apart by the command ledger (below), not by
a lock in memory. One Control Plane per database is still assumed.

### Idempotency, faults and legacy data (R2C, schema v7)

**Request identity (F6).** `client_request_id` belongs to its owner. It returns the earlier session
only if workspace, prompt, scope and acceptance are all the same (`src/request_identity.rs`).
Text is compared as executed: trimmed at the ends, an empty scope is no scope, nothing else is
normalised. The SHA-256 of that payload is stored in `agent_session.request_digest`.

| Repeated request id | Answer |
|---|---|
| same owner, same payload | 200, the same session; no new attempt, no second spawn |
| same owner, other payload | 409 `REQUEST_ID_REUSED`; nothing about the earlier session is returned |
| other owner | an independent request; the first owner's session is never visible |
| row from before v7 whose recorded fields are enough | decided from those fields |
| row from before v7 that cannot be compared | 409 `REQUEST_NOT_COMPARABLE` with the caller's own `session_id`; nothing is dispatched |

A follow-up (`/sessions/{id}/messages`) is identified by session + prompt. The lookup is
always by owner, and workspace ownership is checked again before any dispatch, also on a replay.
Model, runtime and profile are chosen by the server, so they are not
part of the request; the profile revision is recorded on the session.

**Database faults (F5).** `src/db.rs` classifies every driver error from its structured details and
keeps the original message. Every query has a deadline (10 s; 300 s for schema statements), because
the driver waits forever on a database that stopped answering.

| Fault | HTTP | Repeated by the server |
|---|---|---|
| lost write race / stale revision | 409 `REGISTRY_CONFLICT`, only after 30 rounds | yes, re-read and re-decided, with growing pauses |
| constraint | 500 `REGISTRY_CONSTRAINT` | no |
| timeout reported by the database | 504 `JOURNAL_TIMEOUT` | no |
| no answer / connection lost | 503 `JOURNAL_UNAVAILABLE` | no |
| anything else | 502 `JOURNAL_ERROR` | at most 3 times |

Only database transactions are repeated. Dispatch and cancel happen outside them and are never
repeated because a write was lost; the watcher settles such an attempt from the Executor ledger.
`may_dispatch` is the last gate before a dispatch: the attempt must be `REQUESTED`, hold the claim,
and be the only unresolved attempt. An `UNKNOWN` attempt is watched, not sent again.

**Legacy data (F7).** Repair and diagnostic commit together, a finding is written once, and the old
value is kept. One row that cannot be migrated is recorded (`row_not_migrated`) and skipped.
"Blocked" means: a new execution is refused until the attempt is resolved with evidence.

| Found in old data | Action | `registry_diagnostic.code` |
|---|---|---|
| ended attempt with `ended_ms = 0` | kept; no claim; API shows `ended_ms: null` | `ended_without_time` |
| `UNKNOWN` / `CANCEL_UNVERIFIED` with `ended_ms > 0` | time moved to `legacy_ended_ms`; blocked | `contradictory_final_info_reset`, `legacy_cancel_unverified_ended_reset` |
| unresolved attempt without claim | claim restored if free; blocked either way | `claim_restored`, `unresolved_attempt_without_claim` |
| two or more unresolved attempts | none chosen as finished; blocked | `unresolved_attempt_without_claim` |
| attempt without session | kept, never dispatched | `orphan_attempt` |
| session without attempt | kept; blocked | `session_without_attempt` |
| claim without attempt | kept; blocked | `orphan_claim` |
| claim on another session's attempt | kept; blocked | `foreign_claim` |
| claim on an ended attempt | released | `stale_claim_released` |
| unknown phase / status | becomes `UNKNOWN` / `unknown`, original in `legacy_phase` / `legacy_status`; blocked | `unrecognised_phase`, `unrecognised_status` |
| session state differs from its attempt | re-projected from the attempt | `session_state_resynced` |
| unknown Executor instance | stays empty = unknown | none (normal for old rows) |

| Schema | Adds | Since |
|---|---|---|
| v1 | journal, workspace, profile, binding | E02 |
| v2, v3 | `agent_session`, `execution_attempt` | E03 |
| v4 | typed states, connection state, `registry_rev`, `session_active_attempt` | E04.01 |
| v5 | cancellation safety, `registry_diagnostic`, `legacy_ended_ms` | R2A |
| v6 | `executor_instance_id`, re-projection of half-updated sessions | R2B |
| v7 | `request_digest`, `legacy_status`, `legacy_phase`, audit of old rows | R2C |
| v8 | `command_intent` becomes the command ledger; `legacy_state` | E04.06 |

**Modules.** `session_state` (states, transitions, evidence; the only definition of "ended"),
`session_store` (reads and transactions), `session_migrations` (v2-v8), `request_identity`, `db`
(faults, deadline, the one retry loop), `sessions_api` (HTTP), `command_ledger` (command states and
storage, v8), `commands_api` (sending and looking up commands), `containment` (which process belongs
to which execution, R4).

**Names.** `executor_instance_id` is the Executor process. `ledger_epoch` is the ledger's rollback
marker; the column and API field `executor_epoch` keep their E03 name and hold the ledger epoch.

**Lints left as they are.** `too_many_arguments` is allowed on `attempt_update` and
`update_agent_session`: their arguments are the columns of one report. The remaining clippy
warnings are in E01-E03 code (`cancellation.rs`, `io.rs`, `ledger.rs`, `agent-hq-server.rs`, two test
files), and one doc warning is in `poc-fixture.rs`; none is in registry code.

### Process termination safety (R4)

**An exit is not an end.** That the runtime exited says nothing about what it started. An attempt
ends, and its claim goes, only when every process of it is proven stopped, or when it is recorded
that no process was ever created.

**Finding them (`src/containment.rs`).** The Executor is the child subreaper of everything it
starts, so a descendant that loses its parent is adopted by the Executor, not by init. A sweep every
250 ms, and every look before a decision, attributes each living process below the Executor by, in
this order: pid + start time already known; its parent; the token in its environment; the runtime's
own session. An orphan that matches nothing is `unattributed`: it is never signalled, and it blocks
every execution that was running when it started. Processes are therefore never mixed between
attempts.

**Stopping them.** HQ signals only members of the runtime's own session, checked through a pidfd. A
process of the attempt outside that session is found and reported, not killed.

**One finalisation** serves every way to end: exit, crash, success reported by the runtime, Stop;
CLI and server transport. It cleans the session, then looks until two looks in a row are clear.

| Evidence at the end | Attempt | Claim |
|---|---|---|
| runtime reaped, IO ended, `escaped` and `unattributed` empty, two clear looks | COMPLETED / FAILED / CANCELLED | released |
| a process of the attempt still lives | `UNKNOWN`; after Stop `CANCEL_UNVERIFIED` | kept |
| an orphan that might be ours, or `/proc` cannot be read | same | kept |
| Executor gone, or a successor answers | `UNKNOWN` | kept |
| the Executor recorded that nothing was created (`NOT_SPAWNED`) | FAILED, never ran | released |
| exit code, runtime success or connection loss alone | nothing changes | kept |

An unproven natural end is looked at again every second and settles by itself once the last process
is gone. An unverified Stop settles by repeating the Stop. Neither can be forced.

The report says where the evidence comes from: `boundary: "session+ancestry"`, `tracking:
"child_subreaper"`, `ended_by` (`runtime_exit`, `native_outcome`, `cancel`), `subtree_verified`,
`escaped`, `unattributed`. The registry checks these fields itself (`session_state.rs`); a report
without them ends nothing. `SPAWN_FAILED` (a process may exist) stays unresolved; `NOT_SPAWNED`
means the operating system refused to create one.

**Consequences.** After `npm run dev &` in a tool, the session refuses new instructions until that
process ends. If the Executor is replaced while an attempt is open, the attempt stays blocked.

**Not covered** (E04.02 / E04.05, needs a verified cgroup): work handed to a process outside the
Executor (system daemon, `at`, container engine), a program that forges its token to hide, a process
left behind after the Executor itself died, and killing what left the session.

## Command ledger (E04.06, schema v8)

Everything with an effect on a runtime is a command: create a session, send an instruction, answer a
permission request, stop, and the E02 `/executions` start / input / stop. Retry and resume are not
commands of their own: a repetition returns the earlier result, a resume is a new instruction.

**Two halves, one `command_id`, no third ledger.**

| | Authority on | Kept in |
|---|---|---|
| Control Plane | what was asked, by whom, and whether it was sent | `command_intent` (SurrealDB) |
| Executor | what it received and what it did | its JSONL ledger |

Neither ledger holds instruction text or terminal input, only a fingerprint. For terminal input it is an
HMAC-SHA-256 with a random key that exists only in the memory of the running Control Plane: a short secret
cannot be found by trying. The price: after a restart a repeated input cannot be compared and is refused
(`INPUT_NOT_COMPARABLE`), never written twice.

**The rule against a second effect.** A command is stored first (for an attempt, in the transaction that
creates the attempt). Only the write `ACCEPTED -> DISPATCHED` gives the right to send, the database lets
one caller win it, and nothing leads back to `ACCEPTED`. After it a command is asked about, never sent
again. This is at most once plus reconciliation, not exactly once.

| State | Meaning |
|---|---|
| `ACCEPTED` | stored, certainly not sent |
| `DISPATCHED` | being sent, or sent; an effect is possible |
| `ACKNOWLEDGED` | the Executor has it; the effect is unknown |
| `APPLIED` | it took effect (a process exists); not finished |
| `COMPLETED` / `FAILED` | finished, with / without success |
| `REJECTED` | certainly no effect |
| `UNCERTAIN` | it cannot be told; only evidence moves it. A timeout ends here, not in `FAILED` |

**What proves "never arrived".** Each Executor ledger has a random identity. A command is bound to
`ledger_ref` (identity / epoch), the entry count and a checksum over all entries so far. "Not found" counts
only in that ledger, if it still begins with exactly those entries, and with nothing that old purged. The
number of entries is also kept beside the epoch file (`*.entries`): a ledger that opens shorter than that
is an older copy and gets a new epoch, and so does a ledger that is started where one was before. (Without
the length file only the checksum over the entries is left as a check.) The Executor then closes the id
(`void_if_absent`), so a late delivery is refused (`COMMAND_VOID`). A command that reaches another ledger
is refused (`LEDGER_CHANGED`). In every other case the command stays `UNCERTAIN`, the attempt keeps its
claim, and nothing runs.

**Restart.** The Control Plane sends nothing by itself. Open permission and stop commands are looked up;
attempts are reconciled as before; a command that was never sent is dropped (`NOT_SENT`) unless its user
repeats it within the window (30 s for an attempt).

**Permission.** One request, one decision, for one attempt. The same decision again returns its result
(`replayed`). If the answer of the runtime was lost, its own `permission.replied` event decides; if it still
asks, the answer is `STILL_PENDING`, and only the same decision can be made again.

**Stop.** Simultaneous stops share one command. A stop that ended unverified can be repeated (a new
command; stopping twice is safe). A stop after a proven end changes nothing.

| API | |
|---|---|
| `GET /sessions/{id}/commands` | the history: id, type, owner, attempt, workspace, digest, state, reason, `send_count` (0 or 1), times |
| `POST /sessions/{id}/cancel` | optional `client_request_id`, `attempt_id` |
| `POST /sessions/{id}/permissions/{rid}/reply` | optional `attempt_id`; pending requests now carry theirs |
| `POST /executions/{id}/cancel`, `/input` | optional `idempotency_key`; 409 `USE_SESSIONS_API` for an execution of a session |
| 409 `STALE_COMMAND` | for an earlier attempt |
| 409 `PERMISSION_ALREADY_DECIDED` | another decision may already have been applied |
| 502 `COMMAND_UNCERTAIN`, `STILL_PENDING` | see above |

A read grant no longer allows input to, or a stop of, somebody else's execution. Requests are finished even
when the browser disconnects. The browser keeps the id of a command whose answer was lost
(`src/lib/requestIds.ts`).

**Migration v8** claims no more than was known: an old intent without an execution may have been sent, so it
becomes `UNCERTAIN`; only an attempt that never had an intent is `ACCEPTED`.

**No answer.** Every call to the Executor has a deadline. A command without an answer in time is
`UNCERTAIN` and looked up in the background, about 35 times with growing pauses; it is never sent again.

**Who may do what** (checked by the server). A read grant gives the view and the stream of one execution.
Input, stop, permission replies, sessions and their history belong to the owner. `POST /executions` starts
no native work for anybody (`USE_SESSIONS_API`) and takes no id of the shape `hq-…` or with a colon.
`/admin/grant`: only the owner of the execution. `/admin/revoke`: oneself, or the operator.

**Limits.** One Control Plane per database. A restore of the whole Executor state directory (ledger, epoch
and length file together) to the exact moment a command was sent is not recognised. The browser forgets its
ids when the page is reloaded. `/admin/revoke` lasts until the Control Plane restarts.

## Runtime lifecycle (E04.02, schema v9)

The Executor is the only supervisor of runtimes. There is no second one, and no second state machine: what
the attempt *is* stands in the registry (E04.01), what was asked stands in the command ledger (E04.06). The
`lifecycle` object of the API is computed from the registry phase, the last observation of the Executor and
the connection to it. Only a disturbance is stored (`execution_attempt.disturbance_json`: code, detail, when
it began and was cleared), and only when it changes.

**Connection.** Every answer of the Executor is a heartbeat. The Control Plane asks actively (`Ping`) only
when nothing was heard for one interval. `unresponsive` (connected, no answer in time) and `disconnected`
(no connection) are told apart. Neither ends an attempt, frees a claim or starts anything.

| `runtime_state` | Meaning |
|---|---|
| `initializing`, `starting`, `running`, `waiting_permission` | as observed |
| `stopping`, `force_stopping`, `verifying_stop` | a stop under way: SIGTERM, SIGKILL after the grace period, looking for what is left |
| `unverified` | it cannot be told; the claim is held |
| `ended`, `not_started` | proven; the only two that free the claim |

| Event | What happens | Shown as |
|---|---|---|
| The runtime exits or crashes | what it started is ended too, then `FAILED` | `RUNTIME_CRASHED`, `RUNTIME_ENDED_EARLY` |
| Something it started is still alive | `UNKNOWN`, claim held; ends by itself when that is gone | `RUNTIME_END_UNVERIFIED` |
| A stop that is not proven | `CANCEL_UNVERIFIED`, claim held until a repeated stop proves it | `STOP_NOT_VERIFIED` |
| The Executor hangs or is not reachable | nothing changes; asked again after 0.4 s up to 10 s | `EXECUTOR_UNRESPONSIVE`, `EXECUTOR_DISCONNECTED` |
| The Executor was replaced | what is left is looked for and reported, never signalled; the attempt stays held, except when the earlier instance recorded a proven end | `EXECUTOR_REPLACED` |
| The Executor was lost during a start | no second start | `START_INTERRUPTED`, `LEDGER_NOT_COMPARABLE` |
| The Executor gets SIGTERM / SIGINT | takes no new work, ends every runtime (at most 40 s), records the proof, exits | `EXECUTOR_SHUTDOWN` |

**Identity.** A runtime is known by Executor instance, attempt, pid + start time + pidfd, and a token in the
environment of all its processes, which begins with the ledger and the instance. A pid alone is never
believed. An instance cannot speak about an attempt bound to another one.

**One native execution at a time.** A second one waits in the queue (Scheduler, below); nothing of it is
started. Two accounts count. The Executor's: any living process of a native execution on this ledger, also
one left by an earlier Executor. The registry's: an open attempt keeps its slot until it ended with proof,
or until an Executor that has it on its ledger twice found nothing left of it (`slot_free`; that frees the
slot, not the session). If the ledger is lost, nobody can say that any more and the slot stays taken
(recovery: E04.09). `AHQ_MAX_CONCURRENT_EXECUTIONS` asks for more slots; it stays one until containment is
`VERIFIED` and workspaces are protected (E04.04). `AHQ_UNSAFE_CONCURRENT_NATIVE=1` lifts the limit for fake runtimes,
only in a binary built with the `test-support` feature (which `cargo test` switches on and `cargo build` never
has); any other Executor refuses to start when it is set.

**Refused at dispatch.** `RUNTIME_BUSY`, `CAPACITY_INSUFFICIENT`, `POLICY_CHANGED`, `EXECUTOR_CLOSING` and
`LEDGER_CHANGED` are given before the Executor records anything, so the instruction goes back to its place in the
queue and is tried again after `AHQ_QUEUE_BACKOFF_MS` (2 s), doubling up to 30 s. Nobody behind it goes first
meanwhile. Every other definite refusal fails the attempt; an unclear answer is looked up, never sent again.

**Containment** is measured at start and stated, never assumed: `VERIFIED` (a delegated cgroup the runtime
cannot leave), `DEGRADED` (child subreaper, token and ancestry only) or `UNVERIFIED`. `VERIFIED` is not
reachable yet: it needs a host administrator and a user of its own for the runtime (see Resource Manager). Under `DEGRADED` a process that clears its
environment *and* detaches can escape notice while its parent is not watched.

| API | |
|---|---|
| `lifecycle` in a session | `runtime_state`, `runtime_liveness`, `survivors`, `executor` (state, last heartbeat, instance), `freshness`, `termination`, `containment`, `failure`, `actions` (each with the reason when not available) |
| `GET /executor/status` | the connection and the containment, for a signed-in user |
| WebSocket `{"kind":"lifecycle","executor":…}` | on the existing stream, when the connection changes |
| 409 `RUNTIME_BUSY`, 409 `RUNTIME_NOT_OWNED`, 503 `EXECUTOR_CLOSING` | see above; `RUNTIME_NOT_OWNED`: a stop for a runtime of an earlier Executor |

**Limits.** Survivors of a killed Executor are shown, but nobody can stop them through Agent HQ, and while
they live no native work starts; the attempt stays held afterwards (operator recovery: E04.09). If the
ledger is lost too, its tokens are unknown. A refused start is not queued (E04.03).

## Resource Manager (E04.05, schema v10)

Whether one more execution may start, and why not. The Executor measures and holds the policy, because it is
the one on the host. The Control Plane decides, with the reservations of the registry. The Executor looks once
more when the instruction arrives. Both use the same function (`resources::decide`).

**Capacity.** Per resource: `host` (the machine), `limit` (the tightest cgroup limit above the Executor, and CPU
affinity), `effective` (the smaller one), `used`, `available`. What cannot be read is `null` and listed in
`unknown`; it is never zero and never "no limit", and nothing starts on it (`CAPACITY_UNKNOWN`).

**Policy.** Derived from what was measured unless configured: a quarter of the effective capacity is kept free
(Agent HQ, database, everything else), the rest is the budget, one execution gets a quarter of the budget, and
5 % of a disk (at most 10 GiB) stays free. `revision` changes with any number. A setting that cannot be used
stops the Executor's start.

**Reservation.** It stands on the execution attempt (`res_*`: amounts, policy revision, Executor instance) and is
held for as long as the attempt is open; there is no second list. It is written in the transaction that lets the
attempt go (`admit_queued`), before anything is sent. `resource_guard` makes admissions one at a time: whoever
decided on an old picture is asked again. What waits in the queue has none. A replay reserves nothing. A proven end, or a start that provably never happened,
gives it back. `UNKNOWN` and `CANCEL_UNVERIFIED` keep it, except when an Executor that has the attempt on its
ledger found nothing left on the host (`released_without_end`: the capacity is free, the session is not).

Reasons: `EXECUTION_SLOT_EXHAUSTED`, `UNRESOLVED_EXECUTION`, `CPU_` / `MEMORY_` / `PID_CAPACITY_INSUFFICIENT`,
`DISK_PRESSURE`, `MEMORY_PRESSURE`, `CONTAINMENT_UNVERIFIED`, `LIMITS_NOT_ENFORCEABLE`, `CAPACITY_UNKNOWN`.

`admission.reasons` lists all of them with `needed` and `available`. An instruction that finds no
room is queued, not refused. Three more codes come from the
Executor and prove that nothing ran: `CAPACITY_INSUFFICIENT`, `POLICY_CHANGED`, `LIMIT_NOT_APPLIED`.

**Limits.** With a delegated cgroup (an administrator's decision:
`docs/verification/e04-05/ADMINISTRATOR.md`) every execution gets its own cgroup with `cpu.max`, `memory.max`,
no swap and `pids.max`. Values are read back, and at each start of the Executor the kernel is tried out on a
small process. The runtime's process joins before the program starts; if it does not, nothing runs. Without
delegation limits are recorded and not enforced, and that is what the API and the page say.
`AHQ_RESOURCE_ENFORCEMENT=required` refuses to run without them. Limits alone are not containment: the runtime
has the Executor's user, so the level stays `DEGRADED`.

**Monitoring.** Measured when somebody asks, at most once per `AHQ_RESOURCE_SAMPLE_MS`. `usage.source` is `cgroup`
or `proc` (only processes known to belong to the execution; CPU time a process used between the last look and its
end is missing; shared pages count per process). Usage and reservation are always separate numbers.
`RUNTIME_OUT_OF_MEMORY` is said only when the kernel counted an OOM kill in that cgroup. Nothing is stopped or
repeated because of pressure; pressure only keeps new executions out.

| What happens | What follows |
|---|---|
| Measurement fails or the Executor hangs | last numbers stay with their time, `freshness: stale`; the sum is `null` if one part is |
| Controller missing, cgroup or limit cannot be made | the reason in `enforcement.missing`; with delegation: `LIMIT_NOT_APPLIED`, nothing runs |
| Executor crash, lost ledger | reservations stay |
| Control Plane restart | reservations are in the database |
| Policy changed between decision and start | `POLICY_CHANGED`, nothing runs |

| API | |
|---|---|
| `GET /resources` | capacity, policy, enforcement, containment, slots, `reserved`, `used_by_executions`, `admission` (as if one were asked for now), and the caller's own open executions |
| `resources` in a session | `reservation` (state, amounts, policy, instance), `usage`, `freshness` |

| Variable (Executor) | Meaning |
|---|---|
| `AHQ_MAX_CONCURRENT_EXECUTIONS` | slots; stays one, see above |
| `AHQ_RESERVE_*`, `AHQ_BUDGET_*`, `AHQ_ATTEMPT_*` with `CPU_MILLI`, `MEMORY_MB`, `PIDS` | kept free / all executions / one execution |
| `AHQ_MIN_FREE_DISK_MB` | on the disks of the workspaces and of the Executor's state |
| `AHQ_MAX_MEMORY_PRESSURE_PCT` | `some avg10` of memory pressure above which nothing starts (50) |
| `AHQ_RESOURCE_ENFORCEMENT` | `auto` or `required` |
| `AHQ_RESOURCE_SAMPLE_MS` | 5000 (1000 to 60000) |

## Scheduler and queue (E04.03, schema v11)

A valid instruction is always taken in; when it runs is decided by the scheduler (`queue_api.rs`). What is wrong
with the instruction itself is refused as before. Stops, queue cancellations and permission answers never wait.

**One way in, one way out.** The transaction that creates the attempt (phase `QUEUED`) and its command
(`ACCEPTED`, not sent) also creates its `work_queue` row. `admit_queued` is the only way to a runtime: in one
transaction the attempt becomes `REQUESTED` and gets its share of the host and its workspace. Never one of them
without the other. `cancel_queued` is the only other way out. Both write the same rows, so exactly one happens.
A command of a queued attempt cannot be sent, whoever tries (`command_begin`).

**Order.** Higher `priority` first (everything has 0 now), then first come, first served. One pass looks at everything:

| What keeps an entry back | Others behind it |
|---|---|
| no slot, no budget, pressure, unresolved execution, no Executor, maintenance | nobody goes; the first in line is the first to go. All shares are equal, so nobody further back would fit either |
| its workspace is taken (`WORKSPACE_BUSY`, `WORKSPACE_UNRESOLVED`) | go, unless they need the same or an overlapping workspace: `WORKSPACE_QUEUED` |
| workspace gone or not the owner's any more (`WORKSPACE_UNAVAILABLE`), owner revoked (`OWNER_REVOKED`) | go |
| quota of a provider: `provider_hold`, always empty | E04.10 |

A pass runs when a request comes, something ends, the Executor returns, and every 2 s while something waits.

**Never twice.** An attempt that was let go and certainly not sent (command still `ACCEPTED`) goes back to its old
place and gives everything back. Anything that may have been sent is only looked up, never sent again. After a
restart of the Control Plane the queue is as it was; what was let go before the crash is settled the same way.

| API | |
|---|---|
| `POST /sessions`, `POST /sessions/{id}/messages` | 201: let go. **202**: queued (before: 409 `RUNTIME_BUSY` / `CAPACITY_INSUFFICIENT`). 200: replay |
| `queue` in a session | `state`, `position` (among everything that waits; whose the rest is, is not told), `reason`, `reasons`, `enqueued_ms`, `need` |
| `POST /sessions/{id}/cancel` | also takes an instruction out of the queue; nothing was started then |
| 409 `ATTEMPT_QUEUED` | a second message while the first one waits |
| `GET /resources` | `queue.waiting`, `queue.paused` |

## Workspace reservation (E04.04, schema v11)

At most one execution writes to a workspace. Every runtime with a shell or edit tools is a writer, and that is
all of them; there is no parallel reading.

**Identity.** Decided by the server when it is somebody's turn, not when the work was queued: the canonical path plus
`device:inode` of the directory and of everything above it (`workspace.rs`). The same directory under another id, name, link
or mount is the same place; a directory inside another one overlaps with it. The browser only ever sends the id of a
registered workspace. The Executor refuses a working directory that is not what the Control Plane resolved.

**Reservation.** One `workspace_writer` row per attempt: workspace, session, attempt, Executor instance, time, and
`generation`, which only grows. Released in the transaction that ends *its own* attempt with proof, or that puts
it back unsent. `UNKNOWN`, `CANCEL_UNVERIFIED`, a dead Executor and the passing of time release nothing; there is no
lease that runs out. A report about an earlier attempt cannot touch a later one's row. Attempts from before v11 that
are still open get their row at the start.

Not covered: a sub-directory mounted a second time elsewhere, links *inside* a workspace into another one, and a runtime that
writes elsewhere on purpose. It has the user of the Executor; only a user of its own would stop it.

## Environment (CP)

| Variable | Meaning |
|---|---|
| `POC01_HTTP_PORT` | CP HTTP port (default 18080) |
| `POC01_SOCKET_DIR` / `POC01_CP_IDENTITY_FILE` | Executor IPC socket dir / CP identity pin file |
| `AHQ_SURREAL_URL` (fallback `POC07_SURREAL_URL`) | e.g. `ws://127.0.0.1:18002` |
| `AHQ_SURREAL_NS` / `AHQ_SURREAL_DB` / `AHQ_SURREAL_USER` / `AHQ_SURREAL_PASS` | SurrealDB coordinates (dev values only) |
| `AHQ_TOKENS` (fallback `POC07_TOKENS`) | Static dev bearer tokens `principal:token[:expiry_ms]` (regression compat) |
| `AHQ_INITIAL_OWNER_PASSWORD` | **Required on first boot** when no user exists; hashed immediately, never stored/logged. CP refuses to start without it in that state (fail-closed, no default credential) |
| `AHQ_INITIAL_OWNER_PRINCIPAL` | Default `owner` |
| `AHQ_WORKSPACE_ROOT` | Canonicalized at startup; workspace endpoints 503 until set/valid |
| `AHQ_EXECUTOR_QUERY_TIMEOUT_MS` / `AHQ_EXECUTOR_COMMAND_TIMEOUT_MS` | Deadline of a question / a command to the Executor (15000 / 60000; 500 to 300000) |
| `AHQ_EXECUTOR_HEARTBEAT_MS` / `AHQ_EXECUTOR_HEARTBEAT_TIMEOUT_MS` | Interval / deadline of the heartbeat (10000 / 3000; 500 to 60000 / 200 to 30000) |
| `AHQ_QUEUE_PAUSED` | `1`: maintenance; instructions are taken in, none is let go |
| `AHQ_COOKIE_SECURE` | `1` adds the `Secure` cookie attribute |

## Local development (no Docker)

```bash
# 1) SurrealDB (staged binary, POC02.2-verified v4.0.2 asset):
surreal start --user root --pass <dev-pass> --bind 127.0.0.1:18002 surrealkv:///tmp/ahq-e02-data &
# 2) Backend:
AHQ_SURREAL_URL=ws://127.0.0.1:18002 AHQ_SURREAL_PASS=<dev-pass> \
AHQ_INITIAL_OWNER_PASSWORD=<operator-chosen> AHQ_WORKSPACE_ROOT=/tmp/ahq-workspaces \
cargo run --locked --bin agent-hq-server &
# 3) Executor (only needed for execution surfaces; not used by E02 UI):
POC01_SOCKET_DIR=/tmp/ahq-ipc POC01_LEDGER_PATH=/tmp/ahq-ledger.jsonl \
POC01_CP_IDENTITY_FILE=/tmp/ahq-cp.identity POC01_FIXTURE_BIN=/workspace/target/debug/poc-fixture \
cargo run --locked --bin agent-hq-executor &
# 4) Frontend (Vite proxies /api -> 127.0.0.1:18080):
npm run dev
```

## Administrator runtime verification (disposable container)

Mirror of the POC07 runbook pattern (image
`rust:1.100.1-bookworm@sha256:e8e9a265…`, label
`agent-hq.task=AHQ-E02.1`, named volume `agent-hq-e02-work`):

- **Phase 0:** git baseline, image inspect, disk ≥40 GiB free,
  container count, predecessor checksums (commands in repo history
  of POC07.2 runbook apply unchanged).
- **Phase 1:** volume + source tar (`backend/` + root frontend
  sources not needed for backend build) + SurrealDB asset download
  with sha256 `e68d53a5…380c77f8c` verification +
  `cargo generate-lockfile && cargo fetch --locked && cargo build --locked`;
  copy `Cargo.lock`/`build.log` back.
- **Phase 2:** offline test container (`--network none`, limits as
  POC07.2, tmpfs `/tmp`) running
  `cargo test --locked --offline -- --test-threads=1 --nocapture`
  (foundation + streaming suites), output copied back.
  Browser E2E: serve the built frontend (`npm run build` +
  `npm run preview` or `vite dev`) against the CP from the same
  disposable network namespace is **not** assumed; instead the
  walkthrough (login → workspace → reload → logout) is executed by
  the administrator/agent with the dev servers on loopback and
  recorded in the completion report.
- **Phase 3:** remove only POC-E02 container/volume, verify label
  filter empty, volume absent, no `agent-hq` process, disk ≥40 GiB,
  predecessor checksums unchanged. No `docker prune`.

Synthetic credentials (SurrealDB root pass for the disposable
instance, initial-owner password supplied via env by the operator)
exist only inside the disposable volume/container and vanish with it.

## Attention Manager (E04.07, schema v12)

`src/attention.rs` (registry), `src/attention_api.rs` (rules and API). One row per thing a human has to
decide or look at, keyed by what it is about, so an event seen twice adds nothing.

| Kind | Made from | Actions | Closed by |
|---|---|---|---|
| `permission` | the runtime's own list, `perm:{attempt}:{request}` | `approve_once`, `reject` | a completed decision in the command ledger; the runtime, asked afresh, no longer asking; the end of the attempt |
| `recovery` | an attempt `CANCEL_UNVERIFIED`, or `UNKNOWN` longer than the grace time | – | evidence that moves the attempt on |
| `blocked` | a queued instruction whose workspace cannot be used | `cancel_queue` | the instruction leaving the queue, or the condition ending |
| `resource` | a queue reason only an operator can remove, after the grace time | `cancel_queue` | the same |
| `failure` | a `FAILED` attempt nobody turned down | `dismiss` | a human, or a newer instruction |

Waiting for a slot or a workspace is not attention. The runtime offers no free-form input request, so there
is no kind for it.

States: `OPEN` → `ACKNOWLEDGED` (seen, not answered) → `RESOLVED` | `REJECTED` | `EXPIRED` | `CANCELLED` |
`SUPERSEDED`. `UNVERIFIED` = still open, but the runtime could not be asked (Executor unreachable, or a
Control Plane that has just started): no action is offered and an answer is refused
(`ATTENTION_UNVERIFIED`). `EXPIRED` opens again only if the runtime itself still asks.
`AHQ_ATTENTION_GRACE_MS` (30 s) is the grace time.

| API | |
|---|---|
| `GET /attention` | the caller's active items, then the last 100 closed ones, and `counts` (`active`, `open`, `acknowledged`, `unverified`) |
| `GET /attention/{id}` | one item: kind, source, state, reason, detail, actions, session, native session, attempt, Executor instance, native request, owner, agent profile, times, resolver, decision, evidence |
| `POST /attention/{id}/acknowledge` | seen |
| `POST /attention/{id}/respond` `{action}` | the same command as `POST /sessions/{id}/permissions/{rid}/reply`: one per request. Repeating the same answer returns the item; another answer is `ATTENTION_CLOSED` |
| `GET /requests/{client_request_id}` | whether the caller's request was taken in (E0403-R2) |

For E05 (Needs You, notifications): `counts.active` and the items with `active: true` are the whole contract.
The browser polls; there is no push yet.

## Checkpoint and recovery (E04.08, E04.09, schema v13)

`src/checkpoint.rs` (what a checkpoint holds, its digest), `src/recovery.rs` (facts to conditions, actions,
continuity; pure), `src/continuity_api.rs` (when a checkpoint is taken, comparison of the workspace, API).
Matrix and limits: `docs/verification/e04-09/README.md`.

| API | |
|---|---|
| `GET /sessions/{sid}/continuity` | latest checkpoint and history, conditions, actions that exist now, continuity mode, workspace changes, audit |
| `POST /sessions/{sid}/recovery` `{action, attempt_id, phase, seen}` | `check_again`, `stop_leftovers`, `review_workspace` (needs `seen` = `workspace.digest`), `start_from_checkpoint` |

The Control Plane takes a last checkpoint when it is stopped with SIGINT or SIGTERM. The Executor reports
the host's boot id: after another boot, what was unresolved is ended (the processes cannot be alive).

## Quota-aware execution control (E04.10, schema v14)

`src/quota.rs` (state per model, what holds, backoff), `provider_hold` in `src/queue_api.rs`. State comes only
from errors and successes the runtime reports; the remaining quota is not available. A held entry takes no
slot or workspace. Nothing is switched to another model or provider. Evidence and limits:
`docs/verification/e04-10/README.md`.

- `AHQ_QUOTA_BACKOFF_MS`: first pause when no retry time was named (default 30000, doubles, at most 30 min).
- `GET /sessions/{sid}/continuity` carries `provider`.
- Attention kind `quota` (only when a person is needed), action `retry_now`.

## Revocation, default-model routes and runtime version (E04 closure, schema v15)

- `POST /admin/revoke` is stored (table `revocation`), ends every login of the account and survives restarts.
  There is no operation that takes it back. `503 REVOCATION_NOT_STORED` = refused now, repeat the call.
  A Control Plane that cannot read the table does not start. `GET /admin/revocations` is for the operator.
- A provider hold for a session without a model applies only under the runtime configuration that chose
  that model: a digest of the files that decide OpenCode 2.5.1's default (`src/runtime.rs`). A change made
  by the provider or by connecting an account is not seen; `retry_now` remains.
- `AHQ_OPENCODE_BIN` (or `POC03_OPENCODE_BIN`) must be a full path; without one no native execution starts.
  `GET /executor/status` and the continuity view report `runtime.version` and `runtime.compatibility`;
  only 2.5.1 is `verified`.
