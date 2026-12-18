# AHQ-E01-POC07.1 — Real-time Streaming & Recovery: Source Report

Status: **SOURCE READY — READY FOR ADMINISTRATOR RUNTIME VERIFICATION.**
No runtime result is claimed anywhere in this document. Labels:
**SOURCE VERIFIED** (statically inspected in this session),
**DOCUMENTED** (accepted prior POC evidence),
**INFERRED** (engineering conclusion), **ADMINISTRATOR RUNTIME PENDING**
(to be proven by the runbook phases), **NOT RUN**, **BLOCKED**.

## 1. Executive verdict

The POC07 streaming/recovery layer is implemented as an extension of
the accepted POC01.1/POC03 Rust core, isolated in
`poc/e01/poc-07-streaming-recovery/`: a per-session durable event
spool in the Executor, SurrealDB-backed command intent + durable
event journal in the CP, and a WebSocket snapshot→replay→live
subscription service with bounded per-subscriber queues,
authorization/revocation, and uncertain-command reconciliation.
**SOURCE VERIFIED** as written; every runtime claim is
**ADMINISTRATOR RUNTIME PENDING** (README Phases 1–2). No broker,
Live-Query dependency, or live model invocation is used.
R1 correction applied: snapshot consistency is now anchored on an
Executor-captured `head_seq` (§5) with regression test T16.

## 2. Architecture and ownership decisions

```
client ──HTTP (snapshot/command/query, Bearer token)──> agent-hq-server (CP)
client ──WebSocket (authorized subscribe, cursor)───>      │
CP ──SurrealDB 4.0.2 (SDK 4.1.0): command_intent durable BEFORE dispatch;
│                                 durable_event mirror of control events
CP ──UDS authenticated IPC (A09 Option B, unchanged pin/ledger)──> agent-hq-executor
        Executor owns: process lifecycle (A08 tree), PTY sessions,
        per-session event spool (survives CP outage), ledger dispatch authority
```

Ownership stays exactly as mandated: Executor owns execution and
process lifecycle; CP owns client-facing distribution and the durable
command-intent record; SurrealDB journal is CP-side durability, not a
second dispatch authority. WebSocket is distribution only — status
truth is Executor ledger/spool query + journal reconciliation.
Pull-based feed (CP polls Executor `EventFeed` over the existing IPC)
was chosen over a new push channel: it reuses the proven
authenticated boundary unchanged and keeps spooling alive in the
Executor while the CP is down (T06).

## 3. Event contract

`src/events.rs` — `EventEnvelope` (**SOURCE VERIFIED**):

| Field | Semantics |
|---|---|
| `event_id` | Deterministic `"{stream_id}:g{generation}:{stream_seq}"` — the dedupe key |
| `stream_id` | Agent HQ session id (the stream) |
| `generation` | Execution/stream generation (1 in POC07) |
| `stream_seq` | Per-stream monotonic sequence, spool-assigned, never reused (retention truncation keeps numbering) |
| `source_seq` | PTY byte/char offset of the chunk start when applicable |
| `resource_revision` | Stream resource revision (1 for generation 1) |
| `event_type` | e.g. `execution.executing`, `pty.output`, `execution.completed/failed/cancelled` |
| `durability` | `durable` \| `native` \| `pty` \| `ephemeral` (validated set) |
| `source_time_ms` / `received_at_ms` | Source and Agent HQ receipt stamps |
| `payload` | Event body (exit info, PTY text chunk, …) |

Ordering is guaranteed **only within a stream**; no global ordering is
claimed. Classes (mandate §3.1): durable control events are appended
to the Executor spool with fsync and mirrored into SurrealDB
`durable_event`; native-message class is represented by the spool
event model (POC07 fixtures are synthetic — no live native invocation
in this mandate); PTY bytes are bounded chunks from the 50 ms spool
poller with `source_seq` offsets and explicit gap markers when
dropped; ephemeral heartbeats (1 s, WS-layer) may be dropped/coalesced
and are never journaled as durable.

## 4. Command delivery / recovery contract

- Every mutating CP request carries a stable `command_id`
  (the client idempotency key), authenticated principal, target
  session, canonical payload hash (deterministic FNV via the A09
  ledger hasher), permission revision, and the journal intent is
  durable in SurrealDB **before** dispatch (`state=REQUESTED`).
- ACK semantics kept distinct: REQUESTED (journal intent) →
  Executor `prepare`/`DISPATCH_ATTEMPTED` → `EXECUTING` →
  terminal. An HTTP response never upgrades state beyond the
  Executor's evidenced phase.
- Uncertain delivery: `POC07_DROP_SPAWN_ACK=1` deterministically
  simulates a lost ACK **after** a real dispatch (T09). The client
  reconciles via `GET /executions/by-command/{command_id}`; the CP
  answers from journal + Executor ledger query and never dispatches
  again for the same key+hash. Same key + different payload → 409
  (enforced at CP journal and again at the Executor ledger). If no
  session can be evidenced, the answer is `UNKNOWN`, fail-closed,
  mirroring A09 Option B; there is no automatic resend anywhere.

## 5. Reconnect and cursor semantics

WS handshake (`/ws?session_id=…&after_seq=…&generation=…&token=…` or
Bearer header) authenticates, re-checks authorization/revocation/
permission revision, then the server (R1-corrected):

1. captures an authoritative snapshot **as of a consistent head H** —
   the Executor's QueryState returns `(phase, output_tail, head_seq)`
   captured under one entry lock, so the three are mutually consistent;
2. sends `snapshot` with cursor `H` (or `resync_required` on generation
   mismatch / retention expiry, with the same snapshot nested);
3. starts live delivery **strictly after H** from a bounded queue —
   events at or before H are never resent after the snapshot, so they
   cannot overwrite/regress the authoritative snapshot state. The
   snapshot's bounded `output_tail` is the historical baseline;
   there is no separate pre-snapshot replay of state-changing events.

Retention expiry: if `after_seq + 1 < oldest_available_seq`, the
server sends `resync_required` with snapshot + fresh cursor and
declares the gap; it never pretends a complete replay. Clients dedupe
by `event_id` and treat each snapshot as an authoritative re-baseline
(transcript/seq state replaced as of its cursor); transports may
redeliver, logical transcripts may not duplicate (T03/T04/T05/T16
assert exactly this).

## 6. Backpressure and slow-client behavior

- Per-subscriber bounded `tokio::mpsc` channel
  (`POC07_QUEUE_CAP`, default 64; T08 uses 1) between the feed poller
  and the socket sender, per session stream — one slow subscriber
  blocks only its own channel.
- Durable/native events are never silently dropped: on overflow the
  poller emits an explicit `gap` marker (bounded wait) and closes
  that subscription for resync. PTY/heartbeat overflow is dropped,
  counted (`dropped_queue_items_total` in `/healthz`), and surfaced
  as a `gap` marker when delivery resumes.
- Executor spooling, other subscribers, other sessions, and the
  native fixture process are independent of any one subscriber
  (T07/T08 assert fast-client and executor responsiveness).
- Spool retention (`POC07_SPOOL_RETENTION_EVENTS`, default 10000) is
  enforced by the Executor poller/append path; seqs are never reused
  after truncation (T14).

## 7. Authorization and revocation

- CP HTTP/WS authentication: bearer tokens from `POC07_TOKENS`
  (`principal:token[:expiry_ms]`), expiry checked per request;
  unknown/expired → 401. (POC-grade synthetic tokens; production auth
  is E02.)
- Session ownership: creator principal owns the session; additional
  readers only via explicit `/admin/grant` (T02). Cross-principal
  query/subscribe/input/cancel → 403 (T15).
- Freshness: mutating calls may carry `x-permission-revision`; a
  mismatch → 403 `STALE_PERMISSION` with no effect (T12).
- Revocation (`/admin/revoke`): marks the principal revoked and bumps
  its sessions' permission revisions (memory + journal). The WS
  poller re-checks revocation every tick and terminates the
  subscription with a `revoked` marker; reconnect and managed
  operations stay refused (T13). Revocation stops access/delivery;
  it does not claim to kill the native process (stated plainly).

## 8. Source inventory

Basis copied from POC03/POC01.1 (unchanged originals; sha256 prefixes
recomputed at handoff): A08 modules `session/cancellation/io/pidfd/
procfs`, A09 modules `framing/identity/ledger/a09_pidfd/a09_procfs`,
`poc-fixture` (extended with a `ticker` mode), CP/Executor binary
skeletons.

New/changed in POC07 (sha256 prefixes at handoff):
`Cargo.toml` `bd7037e6…` (+ surrealdb =4.1.0, POC02.2 pairing),
`src/events.rs` `d250bbf1…`, `src/journal.rs` `8a11e14c…`,
`src/bin/agent-hq-executor.rs` `92d9af39…` (spool, poller,
`EventFeed`, executing/terminal/cancelled events),
`src/bin/agent-hq-server.rs` `60fd745d…` (auth, journal intents,
snapshot/replay/live WS, bounded queues, revoke/grant, by-command),
`tests/streaming.rs` `5cbfb486…`, `README.md`, this report.
No broker/external messaging dependency was added.

## 9. Test inventory T01–T15

`tests/streaming.rs` — 15 tests, each with its own SurrealDB +
Executor + CP process set (real sockets/WS), deterministic barriers
(spool/batch predicates, ready files), no sleep-only synchronization
for races (bounded polls on observable state):

| ID | Mechanism under test (key assertions) |
|---|---|
| T01 | Live WS delivery of an actual echo event; envelope fields validated |
| T02 | Grant flow: unauthorized → granted → both subscribers receive |
| T03 | Reconnect overlap dedupe by event_id; each logical line exactly once |
| T04 | Cursor reconnect replays exactly the missed range |
| T05 | Snapshot→replay→live under continuous ticker events; contiguous seq coverage, no gap at boundary |
| T06 | CP SIGKILL + restart: executor/ticker survive, missed ticks replayed, no duplicate spawn/transcript |
| T07 | Slow (non-reading) subscriber does not slow the fast subscriber or executor |
| T08 | Queue cap=1 burst: explicit `gap`, health `dropped_queue_items_total ≥ 1`, session still completes |
| T09 | Lost ACK (`POC07_DROP_SPAWN_ACK=1`): by-command reconciliation, spawn_count stays 1 |
| T10 | Idempotency: same key+payload replay (no spawn), different payload → 409 |
| T11 | Executor SIGKILL + restart: phase `RECONCILED_RUNNING` or `UNKNOWN` from ledger evidence, never redispatch |
| T12 | Stale `x-permission-revision` → 403 (no effect); correct revision works; expired token → handshake failure |
| T13 | Revocation terminates live subscription; reconnect + input refused after |
| T14 | Retention=10 truncation → `resync_required` + snapshot on expired cursor, live continues |
| T15 | Cross-principal query/subscribe refused both directions; owners unaffected |
| T16 (R1) | Terminal snapshot at head H cannot regress: no event ≤H after snapshot, final client state == authoritative; live events after a RUNNING snapshot arrive strictly seq>H, contiguous, deduped |

Performance observations are printed by the tests themselves
(latencies are poll-bound, queue drops via `/healthz`, suite wall
time); no SLA/target is claimed from them (mandate §10).

## 10. Resource / security configuration

Runbook profile (unchanged E01 envelope): disposable labelled
container, 2 vCPU / 4 GiB + 4 GiB swap / pids 128, uid/gid 1000:1000,
read-only rootfs (+512 MiB `/tmp` tmpfs), `--cap-drop ALL`,
`no-new-privileges`, no host mounts/sockets/published ports;
Phase 2 `--network none` (all services loopback in one netns:
SurrealDB, Executor IPC, CP HTTP/WS, tests). SurrealDB binary is the
POC02.2-verified v4.0.2 release asset (sha256
`e68d53a5…380c77f8c`, verified in Phase 1 before use). Synthetic
credentials exist only inside the disposable volume.

## 11. Administrator runbook

`README.md` in this directory: Phase 0 preflight (baseline, image,
disk, container count, prior checksums) → Phase 1 lockfile +
SurrealDB staging + build (networked fetch only; `build.log` and
`Cargo.lock` copied back) → Phase 2 offline suite
(`--test-threads=1`, output copied back) → Phase 3 cleanup (volume
removal, checksums, HEAD). One directed remediation round on failure.

## 12. AC01–AC18 (design coverage; runtime pending)

| AC | Covered by | Status |
|---|---|---|
| AC01 real WS streaming | T01 (+all WS tests) | ADMINISTRATOR RUNTIME PENDING |
| AC02 multiple authorized subscribers | T02 | PENDING |
| AC03 stable identity + dedupe | T03/T04 (event_id) | PENDING |
| AC04 per-stream sequence/revision | T05 (contiguous seq), envelope `generation/resource_revision` | PENDING |
| AC05 snapshot/cursor boundary | T05 + T16 (R1 consistent head) | PENDING |
| AC06 reconnect + replay | T04/T06/T16 (snapshot-baseline semantics, §5) | PENDING |
| AC07 CP restart continuity | T06 | PENDING |
| AC08 bounded queue + slow-client isolation | T07/T08 | PENDING |
| AC09 overflow/gap explicit | T08/T14 (`gap`, `RESYNC_REQUIRED`) | PENDING |
| AC10 uncertain command, no resend | T09 | PENDING |
| AC11 idempotency + conflict | T10 (+ journal + ledger) | PENDING |
| AC12 stale permission + revocation | T12/T13 | PENDING |
| AC13 private session isolation | T15 (+T02 pre-grant) | PENDING |
| AC14 executor-restart reconciliation | T11 | PENDING |
| AC15 event-class treatment | T01 (pty), T08 (durable priority/gap), heartbeat ephemeral (§6/§7) | PENDING |
| AC16 resource/latency observations | Test prints + `/healthz` counters | PENDING |
| AC17 cleanup + isolation | Harness Drop guards + runbook Phase 3 | PENDING |
| AC18 predecessors unchanged, Git untouched | Checksums §14 | SOURCE VERIFIED (pre-runtime), re-verify post-runtime |

## 13. Known limitations

- Grants are CP-memory state (owner is recoverable from the journal
  after CP restart; an explicit grant is not persisted across CP
  restart) — disclosed, POC-scoped.
- Journal mirroring of durable events is best-effort from the CP
  poller; the Executor spool remains the feed authority.
- Spool retention truncation rewrites the small per-session file;
  sized for POC scale, not production throughput.
- Pull-model feed latency is poll-bound (~100 ms cadence); no
  Live-Query wakeup is used, deliberately (journal/spool are the
  durability source either way).
- Distinct-UID lifecycle remains NOT RUN (inherited POC01.1
  limitation; POC07 tests are same-uid behind the same A09 pin
  verification). Native-message class is exercised via synthetic
  fixtures only — no live OpenCode invocation in this mandate.
- Snapshot baseline `output_tail` is bounded (16 KiB in the Executor
  query response); while historical backfill beyond the tail is
  carried by the snapshot state, not by event replay (R1 design).
- CP HTTP remains unauthenticated-token loopback (synthetic tokens),
  a POC boundary, not a production exposure design.

## 14. Checksums and Git status

Prior lockfiles recomputed identical at source handoff: A04
`215793c8…`, A05 `7cf31e6a…`, A06 `61b6baa5…`, A07 `e0ee16f7…`,
A08 `f6010f08…`, A09 `1bd0cf71…`, POC01.1 lock `40936b57…`,
POC02.2 lock `efda8c6e…`, POC03 lock `d7aa2cf0…`; POC03 closeout
addendum `7fc21a3d…` unchanged. Git: HEAD
`ba0cf015288a7d6ae7cd08c742693875d60c6cef`, branch `main`, status
only `?? poc/`, `git diff --check` clean. POC07 `Cargo.lock` does not
exist yet at source stage (generated and copied back in Phase 1).

## 15. Final TODO

- [x] Baseline + predecessor evidence inventoried
- [x] Event envelope + spool + journal implemented (source)
- [x] CP snapshot/replay/live WS + authz/revocation implemented (source)
- [x] Uncertain-command handling implemented (source)
- [x] T01–T15 integration tests written (source)
- [x] R1: consistent-head snapshot correction + T16 regression test (source)
- [x] README runbook + this source report
- [x] Predecessor checksums verified unchanged
- [ ] Administrator Phase 1 (lock + SurrealDB staging + build)
- [ ] Administrator Phase 2 (offline T01–T15 + evidence copy)
- [ ] Administrator Phase 3 (cleanup verification)
- [ ] Runtime verification report from actual output; PM Gate A decision

**AHQ-E01-POC07.1 — SOURCE READY — READY FOR ADMINISTRATOR RUNTIME VERIFICATION**
