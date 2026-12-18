# AHQ-E01-POC02.2 — SurrealDB Community Runtime Verification Report

Status labels: **PASS** = proven by actual runtime output in the final
run; **FAIL** = assertion failed; **BLOCKED** = prerequisite unavailable;
**NOT RUN** = not exercised in this mandate. Every runtime claim below is
traceable to the administrator-executed output transcribed in
`poc02-results.txt` (27 lines, sha256 `a8910631252e3bb797d66a1074e12b0146776ef31f98a7f9a56ed5768ba8e5bd`)
and the paste outputs of 2026-12-14. No result was taken from
documentation alone.

## 1. Environment dan versi aktual

| Item | Actual (final run) |
|---|---|
| Host | `tmserver22` (administrator shell), Docker Engine context `default` |
| Repository | branch `main`, HEAD `ba0cf015288a7d6ae7cd08c742693875d60c6cef` (unchanged throughout; no commit) |
| Rust toolchain image | `rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85` (previously verified E01 image, `dac2e4657b59…` truncated in logs) |
| SurrealDB server | **Community v4.0.2**, binary from release asset `surreal-v4.0.2.linux-amd64.tgz` (88,922,108 bytes), asset sha256 `e68d53a556a2ab6cfdba2a91caefc9914de9d4f851af969a234ecbd380c77f8c` verified by `sha256sum -c` in Phase 1; `surreal version` → `4.0.2 for linux on x86_64` |
| Rust SDK | crate `surrealdb` **=4.1.0** pinned in `Cargo.toml` (`default-features=false`, features `protocol-ws`+`rustls`); lockfile sha256 `efda8c6eb03c8c96988768770cad56210d6a9003ff7188f53ff6b571a6926f93` |
| Storage | SurrealKV via `surrealkv://<volume>/poc02run/data-main` (restore instance: `data-restore`), single node |
| Container (Phase 2) | disposable, `--network none`, 2 vCPU, 4 GiB mem + 4 GiB swap, pids-limit 128, uid/gid 1000:1000, read-only rootfs, `--cap-drop ALL`, `no-new-privileges`, named volume `agent-hq-e01-poc02-work` labelled `agent-hq.task=AHQ-E01-POC02.2`, server bound to loopback inside the container only |
| Data | synthetic only (harness literals); root/tenant passwords are synthetic constants in the harness source and died with the volume |

**Run history (honest record).** Three runtime attempts occurred:
(1) `BLOCKED` — server rejected the `db` subcommand: documentation for
the current 4.x line describes `surreal db start/export/import`, but the
standalone **v4.0.2 binary has top-level `start`/`export`/`import`**
(verified in the v4.0.2 server-crate CLI source, `Commands` enum; the
`db` grouping belongs to the newer Surreal CLI wrapper). Harness flags
were otherwise already correct.
(2) `FAIL` cascade — harness setup-ordering bug: DB01 implicitly created
a schemaless `marker` table before `DEFINE TABLE marker SCHEMAFULL`
ran, so schema setup aborted and **no unique index was ever defined**;
DB04/DB05/DB09 duplicates and DB08/DB06 "table/user missing" failures
in that run are artefacts of the undefined schema, **not** SurrealDB
invariant failures. (3) Final run after reordering (schema+fixtures
before DB01): **ALL_PASS**, evidenced by `poc02-results.txt`.
Build iterations before that (delimiter, SDK `Ws` type bound,
`check()` ownership, `use_db` return type) were harness compile errors,
all resolved; final `runtime-poc/build.log` (sha256
`3df08beef37cb08746c2085df7c506b9b31da600eaaab35afbb7f698c9a8edf3`)
shows 0 errors, warnings only.

## 2. SDK compatibility

**DB01 PASS.** SDK crate 4.1.0 ↔ server 4.0.2 pairing is compatible —
the skew noted at discovery (SDK 4.1.0 vs server tag 4.0.2) is resolved
by runtime proof, not assumption:

- `db.version()` returned `Version { major: 4, minor: 0, patch: 2 }`,
  matching the binary's own `4.0.2 for linux on x86_64`.
- `health()` OK; WebSocket connect (`Surreal::<Any>::init()` +
  `connect("ws://127.0.0.1:18000")`), root `signin`, `use_ns/use_db`.
- Parameterized query proven: `CREATE marker SET label=$label, …`
  with three `.bind(...)` parameters, record returned and matched.
- Dedicated transaction (`begin()` → query → `commit()`) committed and
  was visible from a fresh connection after reconnect.
- DB-scoped `Database{namespace, database, username, password}`
  signin works (DB06).

Integration gotchas established for E02 (all from compiler/runtime
evidence): the connection type is `Surreal<Any>`/ws `Client`, not
`Surreal<Ws>` (`Ws` is an engine-configuration marker);
`IndexedResults::check()` consumes the response and returns it
(`let mut resp = resp.check()?` rebind pattern required);
`use_db()` returns the previous `(ns, db)` selection, not `()`.

## 3. Schema dan transaksi

Per-tenant database (namespace `poc02ns`, databases `tenant_a` /
`tenant_b`), all `SCHEMAFULL` with typed fields and `ASSERT`:

- `marker(label, revision int, note)` — durability/strictness probes.
- `reservation_claim(tenant_id, resource_id, slot, principal,
  idempotency_key, payload_hash, revision)` with
  **`DEFINE INDEX … FIELDS tenant_id, resource_id, slot UNIQUE`**.
- `execution(principal, idempotency_key, payload_hash, state, revision)`
  with **`DEFINE INDEX … FIELDS principal, idempotency_key UNIQUE`**.
- `work_item(title, state, owner, revision)`, seeded as `work_item:wi1`
  at revision 5.
- `refcheck(label, work_item record<work_item>)` — typed relation probe.
- DB users `tenant_a_user` / `tenant_b_user` (`DEFINE USER … ON
  DATABASE`), root used only for setup/verification.

Transaction semantics observed live (snapshot isolation): concurrent
transactions read their own snapshots; write conflicts surface at
`COMMIT` as retryable errors (§5); conditional revision updates detect
stale writers at commit (§4 DB08).

## 4. Hasil DB01–DB12

| ID | Status | Key evidence (final run) |
|---|---|---|
| DB01 compatibility | **PASS** | §2; server `Version{4,0,2}`, health/params/tx/reconnect OK |
| DB02 persistent connection | **PASS** | same WS client queried successfully **after** SIGTERM restart (`same_client_recovered=true`); fresh connection also OK; no hang |
| DB03 strict schema | **PASS** | wrong type, missing label (`NONE`), empty-label ASSERT, and unknown field on SCHEMAFULL all rejected with field-level errors (§4 DB03 line) |
| DB04 exclusive reservation | **PASS** | first claim OK; sequential duplicate rejected by `reservation_claim_unique`; final count 1 |
| DB05 concurrent reservation | **PASS** | §5: exactly one winner of two racing processes; loser commit conflict; retry rejected; count 1 |
| DB06 tenant read isolation | **PASS** | §6: A reads own fixture; `use_db(tenant_b)` **rejected** ("You don't have permission to change to the tenant_b database") |
| DB07 tenant write isolation | **PASS** | §6: cross-tenant update/insert ineffective (0 rows in B's scope — session confined to A); root verifies B secret unchanged (note/revision intact), no `EVIL` row in B |
| DB08 revision consistency | **PASS** | both connections read revision 5; exactly one conditional update committed (winner A, final revision 6, state `A-WON`); loser got commit-time write conflict — no silent lost update |
| DB09 idempotency | **PASS** | duplicate `(principal,key)` with same **and** different payload hash both rejected by `execution_unique`; final count 1, no second effect |
| DB10 restart recovery | **PASS** (process level) | committed marker rev 7 present after SIGTERM restart **and** after SIGKILL restart; uncommitted insert made before SIGKILL **absent** after restart. **Host power-loss: NOT RUN** (§7) |
| DB11 backup/restore | **PASS** | §8: export→fresh instance→import; counts, WI1 state/revision, typed relation, uniqueness probe, and tenant isolation all re-verified on restored data |
| DB12 licensing/version record | **PASS** | server asset name+sha256, tag v4.0.2, SDK pin 4.1.0, lock sha256 recorded (§1, §13); licence-files provenance per L01 (v4.0.2 BSL params; SDK workspace licence-file) |

## 5. Concurrency evidence

**DB05 design:** two **separate harness worker processes**, each with its
own WebSocket connection. Each calls `begin()` first and writes a ready
file; only after *both* transactions are begun does the harness release
the go-barrier. Both then `CREATE` the identical claim
`(tenant_a, res-race, slot-1)` and `COMMIT`.

Observed (verbatim outcomes): worker A `create=OK commit=OK`; worker B
`create=OK` (own snapshot) then
`commit=ERR … Transaction conflict: Transaction write conflict. This transaction can be retried`.
Final table: exactly 1 row, holder `user-a`. A subsequent retry insert
of the same tuple was rejected by the unique index
(`reservation_claim_unique already contains ['tenant_a','res-race','slot-1']`).
This is precisely the database-guaranteed exactly-one-winner pattern
designed in POC02.1 §7 — no application check-then-insert involved.

**DB04** (sequential): second identical claim rejected immediately by
the same unique index. **DB08:** interleaved transactions on two
connections both read revision 5; both conditional updates applied in
their snapshots (`loser_upd=Ok(1)`), but only A's commit succeeded —
B's commit returned the same retryable write-conflict; final state
`A-WON` revision 6. **DB09:** `(principal, idempotency_key)` unique
index rejects replays regardless of payload hash; exactly one
execution row exists.

## 6. Tenant isolation evidence

Shape: one database per tenant, scoped `ON DATABASE` users, root only
for setup/verification. Observed:

- Tenant A user signs in to `tenant_a`, reads its own `A-FIXTURE` (OK).
- `use_db("tenant_b")` as A user is **rejected at selection**:
  `You don't have permission to change to the tenant_b database`.
  (Identity manipulation via database selection therefore fails before
  any query reaches B.)
- Fresh A session repeats the attempt: `a_use_db_b_ok=false`; the
  subsequent cross-tenant `UPDATE … WHERE label='B-SECRET'` affected
  **0 rows** and the `CREATE … 'EVIL'` landed (if anywhere) outside B
  (`cross_insert_landed_outside_b=YES`) — the session remained confined
  to tenant A.
- Root verification of B afterwards: `B-SECRET` unchanged
  (`note='tenant-b-private'`, revision 3), no `EVIL` row in B.
- Re-probed on the restored instance (§8): same rejection.

No cross-tenant read or write was observed in any attempt. The
per-tenant-database boundary is enforced by the server's per-database
permissions, not by query discipline.

## 7. Durability dan recovery evidence

Sequence executed against the SurrealKV data directory:

1. Committed `DB10-DURABLE` (revision 7) plus earlier committed markers.
2. **SIGTERM** shutdown → restart same data directory: durable marker
   present at revision 7, DB01 marker present; the pre-restart WS
   client queried successfully after restart (DB02).
3. Opened a transaction, issued an insert (`DB10-UNCOMMITTED`), did
   **not** commit, then **SIGKILL**ed the server process → restart:
   committed marker still present at revision 7; the uncommitted
   insert is **absent**. No committed transaction was lost; nothing
   uncommitted leaked in.

**Host-crash durability: NOT RUN.** Power loss / host crash cannot be
exercised safely inside the disposable container, and process-kill
survival does not prove fsync-on-commit behaviour under host power
failure. This remains a deployment-qualification item for the chosen
SurrealKV configuration/volume (documented fsync semantics + a
host-level crash test on disposable infrastructure) — recorded as
unproven, **not** as failed.

## 8. Backup/restore evidence

Mechanism: official logical `export`/`import` CLI (top-level
subcommands in v4.0.2, §1) against the running servers.

- Export: `tenant_a` 5,165 bytes (sha256
  `b63fa7498b91b8c55efdb9cc82533d4a55404c7b98e57eadb7bf7f71703e5017`),
  `tenant_b` 4,028 bytes (sha256
  `cb7aadb2432168a9235061f97b0a558014d35e26ff5c8c3dee43c39b474e5b44`);
  both exports contain schema+index definitions and data.
- Restore: fresh SurrealKV instance on loopback port 18001, import of
  both tenant dumps exit 0 ("Import executed with no errors").
- Verification **on restored data** (not byte trust):
  counts `race=1, single=1, markers_a=5, work=1, markers_b=1` equal to
  source counts captured immediately before export;
  `WI1` restored at `(state=A-WON, revision=6)`, equal to source;
  typed relation survives —
  `RefOut { label: "ref-wi1", work_item: Some(RecordId { table: "work_item", key: "wi1" }) }`;
  uniqueness probe (re-claiming `(tenant_a, res-race, slot-1)`) rejected
  by `reservation_claim_unique` on restored data;
  DB users were carried by the export (`tenant_a_user already exists`
  on re-define) and the restored A user reads its own fixture while
  `use_db(tenant_b)` is again rejected.
- Point-in-time recovery is **not** claimed: this was a logical
  export/import at a quiescent point, per POC02.1 §11. Secret handling
  for exported users in a real deployment is a separate operational
  requirement.

## 9. Resource usage

Measured in the final run (tiny synthetic dataset — footprint figures
describe this dataset, **not** Agent HQ production scale):

- Harness wall time (self-reported): **5 s** for DB01–DB12 including
  two restarts, export and restore.
- Harness process peak RSS (`VmHWM`): **12,924 kB**. Server-child RSS
  was not separately measured (recorded honestly as unmeasured).
- Data volumes: `data-main` 76K, `data-restore` 72K, exports 16K
  total; server logs 18K + 6.5K.
- Acquisition artefacts on the volume (`bin/` 661M: release tarball,
  extracted copy, binary) are download overhead, not runtime footprint.
- The suite completed inside the E01 container envelope (2 vCPU,
  4 GiB + 4 GiB swap, 128 pids, offline) with no limit pressure
  observed. No throughput/latency claim is made from this run.

## 10. Cleanup evidence

Administrator cleanup output (2026-12-14) verified: volume
`agent-hq-e01-poc02-work` removed (`volume absent: ok`), no container
with label `agent-hq.task=AHQ-E01-POC02.2` remains, no `surreal`
process on the host, disk 48G available, total container count
unchanged at **47**, and A04–A09 lockfile checksums byte-identical to
baseline (A04 `215793c8…`, A05 `7cf31e6a…`, A06 `61b6baa5…`, A07
`e0ee16f7…`, A08 `f6010f08…`, A09 `1bd0cf71…`; POC02 lock
`efda8c6e…`). No `docker prune` was used in any phase. Repository:
HEAD `ba0cf015288a7d6ae7cd08c742693875d60c6cef` unchanged, `git status`
shows only untracked `poc/`. Server processes were stopped by the
harness itself (`SERVERS_STOPPED`) before container exit.

## 11. Acceptance matrix

| Mandate gate (POC02.2 §5) | Result |
|---|---|
| DB04 exclusive reservation | **PASS** |
| DB05 concurrent reservation | **PASS** (two processes, exactly one winner) |
| DB06 tenant read isolation | **PASS** |
| DB07 tenant write isolation | **PASS** |
| DB10 durability (process SIGTERM/SIGKILL) | **PASS**; host-crash sub-item **NOT RUN** |
| DB01 server/SDK compatibility | **PASS** (4.1.0 SDK ↔ 4.0.2 server, measured) |
| DB11 backup/restore invariants | **PASS** |
| DB02/DB03/DB08/DB09/DB12 (discovery matrix) | **PASS** (all) |

Fallback trigger (DB04/DB05, DB06/DB07, or DB10 failure) **not fired**.

## 12. Keputusan akhir

**PASS — for the POC-02 executable scope.**

All mandatory invariants were proven at runtime on the pinned pair
(server v4.0.2 Community + SDK 4.1.0, SurrealKV): exclusive reservation
under true two-process concurrency, tenant isolation enforced by
per-database permissions, revision/idempotency conflict detection,
process-kill durability with uncommitted rollback, same-client
reconnect after restart, and backup/restore that reproduces the
invariants on a fresh instance.

Explicit qualifications (not POC failures, but not proven either):
**(a)** host power-loss durability — NOT RUN, deployment
qualification required (§7); **(b)** scale/performance beyond a tiny
synthetic dataset with two connections — unmeasured; **(c)** the
commercial external-SaaS licence scope from L01 is unchanged by this
runtime pass (PM internal-use acceptance governs POC/E01 scope).
Single-node Community has no replication/HA in this shape — that is
an architecture constraint to carry into E02, not a POC-02 failure.

## 13. Rekomendasi

**Proceed with SurrealDB Community as the Agent HQ database for the
internal scope** (PM decision POC02.2 §1 stands, now runtime-backed).
**PostgreSQL + SQLx remains the documented fallback, untriggered** —
revisit only if a future gate (host-crash qualification at scale,
HA/replication requirement, or a licence-scope change) fails.

Carry into E02: pin server asset sha256
(`e68d53a5…`, `surreal-v4.0.2.linux-amd64.tgz`) and SDK lockfile
(`efda8c6e…`) as the DB12 provenance set; reuse the proven patterns —
UNIQUE-claim reservations, `(principal, key)` idempotency, conditional
revision updates, database-per-tenant with scoped users, CLI
export/import restore verification; and the API gotchas of §2
(`Any`/`Ws`-marker distinction, `check()` ownership, `use_db` return).
Re-verify the pinned SDK package's licence file at adoption time per
L01 §2.2 — runtime PASS does not alter the licensing analysis.

**Evidence inventory:** `poc02-results.txt` (`a8910631…`),
`runtime-poc/build.log` (`3df08bee…`, 0 errors),
`runtime-poc/Cargo.lock` (`efda8c6e…`), `runtime-poc/src/main.rs`
(`73d642a0…`), `runtime-poc/Cargo.toml` (`d6774593…`),
`runtime-poc/README.md` (`79099dd5…`). New/modified files are confined
to `poc/e01/poc-02-surrealdb/` (this report, `poc02-results.txt`,
`runtime-poc/`, and the L01 PM addendum); no tracked file was changed,
no commit or push made.
