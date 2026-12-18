# AHQ-E01-POC07.2 — Real-time Streaming & Recovery: Runtime Verification Report

Evidence: `poc07-test-output.txt` (sha256
`d88ee785f79c4331236770a62f9557eeca5d503931b1e213e3ece2ff71fc4949`),
`build.log` (`7e73605ebed4aa0f336d831d85a6a9627a96e40f5dd62e94cc88c5bf187393f2`, 0 errors),
`Cargo.lock` (`9ab58fecd33664e87b0299114d2eeb377cd032e999b59194fb350d21d53b442b`),
plus administrator terminal output of 2026-12-15 for phases whose
output is not retained in files (inspect, sizes, cleanup). Labels:
**RUNTIME VERIFIED** (proven by final-run output), **SOURCE VERIFIED**,
**NOT RUN**, **BLOCKED**.

## 1. Executive verdict

**PASS.** All 16 integration tests passed in one offline suite run
(`test result: ok. 16 passed; 0 failed`, `TEST_EXIT=0`, container exit
0) against real SurrealDB 4.0.2 + Executor + CP processes: live WS
streaming, multi-subscriber authorization, cursor reconnect/replay
with deduplication, snapshot boundary consistency incl. the mandated
T16 regression, CP restart continuity, executor-restart
reconciliation, bounded-queue overflow with explicit gaps, lost-ACK
reconciliation without duplicate dispatch, idempotency, stale
permission/expiry, revocation, retention resync, and cross-principal
isolation. Cleanup is verified complete.

## 2. Preflight evidence

Agent-side (read-only, this session): HEAD
`ba0cf015288a7d6ae7cd08c742693875d60c6cef` on `main` matching the
mandated baseline, status only `?? poc/`, predecessor checksums
(A04–A09 locks, POC01.1/POC02.2 reports, POC03 lock + closeout)
recomputed identical before the run. Administrator Phase 0 output
(image identity, disk, container count) was scrolled from the
captured paste; the final cleanup observation (§14) records the
post-run state. No baseline discrepancy was found.

## 3. Image identity

`rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85`
(the E01-verified image used by every predecessor POC), pulled by
digest (`--pull=never` thereafter; image present locally).

## 4. Dependency acquisition and Cargo.lock

Phase 1 (networked, disposable fetch container): SurrealDB release
asset `surreal-v4.0.2.linux-amd64.tgz` downloaded and verified
against sha256 `e68d53a556a2ab6cfdba2a91caefc9914de9d4f851af969a234ecbd380c77f8c`
(POC02.2-verified asset digest) before extraction; staged binary
reported `4.0.2 for linux on x86_64` in the test container.
`cargo generate-lockfile && cargo fetch --locked` produced
`Cargo.lock` sha256
`9ab58fecd33664e87b0299114d2eeb377cd032e839b59194fb350d21d53b442b`
(93.2 kB copied back; identical across the successful iterations —
no dependency changed during remediation).

## 5. Compilation result

Final build: `Finished dev profile … in 2m 02s`, 0 errors
(2 cosmetic warnings in tests). Earlier iterations failed compile
for diagnosed harness/source slips (missing `Instant` import,
borrow-across-`append_event` at three sites, one closure lifetime in
T02) — each fixed in source and rebuilt; no dependency or
architecture change resulted.

## 6. Results T01–T16

```
test t01_live_event_delivery ... T01 PASS execution=exec-1466-cp-1466-1
test t02_multiple_subscribers ... T02 PASS execution=exec-1512-cp-1512-1
test t03_duplicate_and_reconnect_dedupe ... T03 PASS execution=exec-1558-cp-1558-1 cursor=3
test t04_reconnect_from_cursor ... T04 PASS execution=exec-1604-cp-1604-1 cursor=3
test t05_snapshot_boundary_no_gap ... T05 PASS execution=exec-1650-cp-1650-1 cursor=6 snap_head=11 last=14
test t06_control_plane_restart ... T06 PASS execution=exec-1696-cp-1696-1 cursor=3 ticks=2->9
test t07_slow_client_isolation ... T07 PASS execution=exec-1747-cp-1747-1
test t08_burst_overflow_gap ... T08 PASS execution=exec-1793-cp-1793-1 dropped_total=52
test t09_lost_command_ack_reconcile ... T09 PASS session=exec-1839-cp-1839-1 head_seq=3 ... spawn_count=1
test t10_idempotency_and_conflict ... T10 PASS execution=exec-1885-cp-1885-1
test t11_executor_restart_uncertain ... T11 PASS execution=exec-1931-cp-1931-1 phase_after_restart=UNKNOWN
test t12_stale_permission_and_expiry ... T12 PASS execution=exec-1982-cp-1982-1 revision=1
test t13_revocation_stops_delivery ... T13 PASS execution=exec-2028-cp-2028-1
test t14_retention_expired_resync ... T14 PASS execution=exec-2074-cp-2074-1
test t15_session_privacy_isolation ... T15 PASS alice=exec-2120-cp-2120-1 bob=exec-2120-cp-2120-3
test t16_snapshot_boundary_consistency ... T16 PASS terminal_head=2 live_head=2 last=5
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 47.21s
```

## 7. Special evidence — T05 and T16

- **T05:** first connection applied seqs through cursor 6; after a
  disconnect + continued ticker production, reconnect snapshot head
  was 11 and live delivery continued contiguously to seq 14 — no
  missing event across the snapshot/live boundary.
- **T16 (mandated scenario, literal):** silent fixture stream is
  exactly EXECUTING (seq 1) → COMPLETED (seq 2) — asserted against
  the spool file itself (2 events, types verified). Reconnect with
  cursor 0 received snapshot `COMPLETED` with cursor **H=2**, and
  **no** event at or before H was delivered after it (regression/
  duplication check over a 1.5 s window); final client phase equals
  authoritative query phase at the same head. Part 2 (ticker):
  snapshot at live_head=2, subsequent events strictly seq>2 in
  order to last=5, tick application unique (no duplicate) and
  contiguous. Runarians: terminal_head=2, live_head=2, last=5 (T16 PASS line).

## 8. CP restart and Executor restart evidence

- **T06 (CP):** CP SIGKILLed mid-ticker; Executor and ticker kept
  spooling; restarted CP (new pin) reconnected from cursor 3 and
  replayed/re-baselined ticks 2→9 unique, spawn_count stayed 1.
- **T11 (Executor):** Executor SIGKILLed during a hold session;
  restarted Executor answered from ledger evidence with phase
  `UNKNOWN` (fixture had EOF-exited when the PTY master died) —
  honest uncertain outcome, spawn_count stayed 1, no redispatch.

## 9. Uncertain-command reconciliation evidence

T09: with the deterministic lost-ACK injection the client received
502 `ACK_LOST` **after** a real dispatch; `GET
/executions/by-command/t09-key-1` reconciled to the live session
(`head_seq=3`, `phase=RUNNING`, census/root pid present) with
spawn_count exactly 1, and the session remained usable. T10 proved
same-key/same-payload replay (200, same session, no spawn) and
same-key/different-payload conflict (409, spawn_count unchanged).

## 10. Authorization, revocation, and isolation evidence

T02 grant flow (403 before grant, both subscribers after), T12 stale
`x-permission-revision` → 403 with no effect and expired token →
handshake refused, T13 revocation terminated the live subscription
and refused reconnect/input, T15 cross-principal query/subscribe
refused in both directions while owners retained access. Executor
peer verification (A09 pin) remained in force underneath all of it;
spawn counts confirm no unauthorized spawn in any test.

## 11. Backpressure and retention evidence

T07: fast subscriber kept receiving the full line sequence while a
second subscriber never read. T08 (queue cap 1): after the flood,
`/healthz` reported `dropped_queue_items_total=52` and the slow
subscriber observed an explicit `gap`; the session then completed
normally (exit input → `COMPLETED`, direct reaped). T14: with
retention=10 the spool truncated (seqs never reused); reconnect from
an expired cursor received `resync_required` + authoritative
snapshot and live delivery continued.

## 12. Container security inspection

`docker inspect` of the Phase 2 test container (final run):
`NanoCpus=2000000000 Memory=4294967296 MemorySwap=4294967296
User=1000:1000 Network=none Readonly=true CapDrop=["ALL"]
SecurityOpt=["no-new-privileges:true"] RestartPolicy={"Name":"no",…}
Mounts=[volume agent-hq-e01-poc07-work at /workspace RW] Ports={}`
and `PidsLimit=128`. Runtime probes inside: uid=1000,
`docker socket absent: ok`, SurrealDB `4.0.2` from the staged binary.

## 13. Resource usage and latency observations

Suite wall time 47.21 s (16 tests, serial); test-profile compile
34.01 s; main build (final iteration, incremental) 2m 02s cold.
Workspace sizes before cleanup: `poc07run` 661M (incl. SurrealDB
archive+binary staging), `target` 2.1G, `.cargo` 530M on the
disposable volume. Poll-bound delivery latency is observable in
test behavior (events arrived within poll intervals) but no
percentile latency claim is made from this run; blueprint numbers
(100 ms / 3 s / 50 ms) remain hypotheses, not gates. Disk after
cleanup: 50G available.

## 14. Cleanup evidence

Volume `agent-hq-e01-poc07-work` removed (`volume absent: ok` —
also re-verified agent-side read-only after the run), label filter
`agent-hq.task=AHQ-E01-POC07.2` empty, no `agent-hq*` process on the
host, container total 38 at cleanup (host count changed during the
day from earlier 47 baselines due to unrelated host workloads;
POC07-owned resources are zero by label and volume checks, which are
the controlling evidence). No `docker prune` used in any phase.
Harness Drop guards kill SurrealDB/Executor/CP children on every
path. Iteration history (for transparency): build failures
(imports/borrows), one test-compile lifetime error, one journal
`SELECT … RETURN AFTER` parse failure that failed all spawns, and
the 10/16 → 15/16 run diagnosed in session — each fixed in source
with a directed rerun; the final run above is the evidence of record.

## 15. Predecessor checksum comparison

Recomputed at cleanup and identical to all baselines: A04
`215793c8…729b6`, A05 `7cf31e6a…c7f`, A06 `61b6baa5…d662a`,
A07 `e0ee16f7…d68`, A08 `f6010f08…d81`, A09 `1bd0cf71…9d5`,
POC01.1 lock `40936b57…`, POC02.2 lock `efda8c6e…`, POC03 lock
`d7aa2cf0…`; POC01.1 report `bec5e670…`, POC02.2 report
`8aa1d639…`, POC03 closeout `7fc21a3d…` unchanged.

## 16. Git status and HEAD

HEAD `ba0cf015288a7d6ae7cd08c742693875d60c6cef` (unchanged), branch
`main`, status only `?? poc/`, `git diff --check` clean (exit 0).
No commit, push, merge, or deploy.

## 17. Acceptance criteria AC01–AC18

| AC | Verdict | Basis |
|---|---|---|
| AC01 real WS streaming | **PASS** | T01–T08, T13–T16 live WS delivery |
| AC02 multiple authorized subscribers | **PASS** | T02 |
| AC03 stable identity + dedupe | **PASS** | T03/T04 (event_id dedupe, unique transcripts) |
| AC04 per-stream sequence/revision | **PASS** | T05 contiguous seqs; envelope generation/revision fields |
| AC05 snapshot/cursor boundary | **PASS** | T05 + T16 (head-consistent snapshot) |
| AC06 reconnect + replay | **PASS** | T04/T06 |
| AC07 CP restart continuity | **PASS** | T06 |
| AC08 bounded queue + slow-client isolation | **PASS** | T07/T08 |
| AC09 overflow/gap explicit | **PASS** | T08 gap + dropped_total=52; T14 resync |
| AC10 uncertain command, no resend | **PASS** | T09 (+T11) |
| AC11 idempotency + conflict | **PASS** | T10 (409 on payload conflict) |
| AC12 stale permission + revocation | **PASS** | T12/T13 |
| AC13 private session isolation | **PASS** | T15 (+T02 pre-grant refusal) |
| AC14 executor-restart reconciliation | **PASS** | T11 (`UNKNOWN` from evidence, no redispatch) |
| AC15 event-class treatment | **PASS** | durable fsync+mirror, PTY bounded chunks with source_seq, ephemeral heartbeat drops counted (T01/T08/T14) |
| AC16 resource/latency observations | **PASS** | §13 measurements recorded (no SLA claimed) |
| AC17 cleanup + isolation | **PASS** | §14 + inspect §12 |
| AC18 predecessors unchanged, Git untouched | **PASS** | §15/§16 |

## 18. Remaining limitations (proven bounds, not failures)

- Snapshot historical baseline is the bounded `output_tail`
  (16 KiB) — older PTY history beyond the tail is not replayed as
  events after a snapshot (by R1 design).
- Grants are CP-memory state (owner recoverable from journal after
  CP restart; an explicit grant is not persisted across CP restart).
- Journal mirroring is best-effort from the CP poller; Executor
  spool is the feed authority.
- Distinct-UID full lifecycle remains NOT RUN (inherited POC01.1
  limitation; POC07 tests are same-uid behind the A09 pin).
- Feed latency is poll-bound (~100 ms CP poll cadence); no
  percentile latency claim is made.
- Spool retention truncation rewrites the per-session file (POC
  scale, not production throughput).

## 19. Final TODO

- [x] Phase 0 preflight (baseline, checksums, image/disk/container state)
- [x] Phase 1 dependency acquisition + SurrealDB staging + build (lockfile preserved)
- [x] Phase 2 offline suite T01–T16 — **16 passed, container exit 0**
- [x] Phase 3 cleanup verification (volume/label/process/disk/checksums)
- [x] Final integrity check (HEAD, diff --check, predecessor checksums)
- [x] This runtime verification report
- [ ] PM Gate A E01 decision

**AHQ-E01-POC07.2 — RUNTIME VERIFICATION PASS**
