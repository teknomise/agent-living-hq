# AHQ-E01-POC02.1 — SurrealDB Feasibility Discovery

Status: read-only discovery. No installation, database, migration, or runtime
experiment was performed. Labels: **VERIFIED** (checked against a primary
source on 2026-12-14), **DOCUMENTED** (stated in official documentation),
**INFERRED** (engineering conclusion), **UNVERIFIED** (requires POC-02
runtime proof), **BLOCKED** (cannot be proven in the current environment).

## 1. Executive Summary

**Recommendation: CONDITIONAL GO — SurrealDB.**

The critical Agent HQ invariants have database-level mechanisms in current
SurrealDB (4.x): a `UNIQUE` composite index makes concurrent reservation
insertion exactly-once at commit time on *every* storage engine, snapshot
isolation detects write conflicts at commit (no silent last-writer-wins),
`FOR UPDATE` extends conflict detection to read-only decisions on named
records, strict schemafull tables enforce field types/assertions, and
per-database credentials exist for tenant scoping. The official Rust SDK is
published (4.1.0 on crates.io, updated 2026-12-08) and targets the same
async model as the proven A04–A09 stack.

The conditions are material and are exactly what POC-02 must prove on the
chosen engine (SurrealKV, the only on-disk Community engine in 4.x):
(1) two-connection exclusive reservation under real concurrency,
(2) tenant isolation with scoped credentials (not just query discipline),
(3) kill-and-restart durability of committed data, (4) backup/restore
preserving invariants, and (5) server/SDK version pairing — the latest
tagged server release found is **v4.0.2 (2026-12-04)** while the crates.io
SDK reports **4.1.0**; compatibility is **UNVERIFIED** until DB01 runs both.

Licensing is a real constraint to record, not a blocker for the intended
shape: the core is under BSL 1.1 with an Additional Use Grant permitting
use other than as a third-party Database Service (§3). Agent HQ would use
SurrealDB internally as its own product database — inside that grant on a
plain reading — but a written deployment-shape confirmation is a POC-02
precondition, not something this discovery asserts as legal advice.

If DB04/DB05 (exclusive reservation) or DB10 (durability) fail on
SurrealKV, the fallback trigger in the System Blueprint fires and
PostgreSQL+SQLx becomes the recommendation (§12).

## 2. Environment Baseline

- Repository `/usr/local/share/ai-projects/agent-living-hq`, branch `main`,
  HEAD `ba0cf015288a7d6ae7cd08c742693875d60c6cef`, tracked tree clean,
  `poc/` untracked. **VERIFIED** this session.
- Host `tmserver22`: Ubuntu 22.04 LTS, x86_64, 20 logical CPU, 31 GiB RAM,
  48G disk available. Docker Engine 23.0.6 local, context `default`.
  **VERIFIED** (A01–A09 evidence chain; re-checked during A09.2.4).
- SurrealDB binary: **not installed** (`command -v surreal` empty).
  Docker image for SurrealDB: not pulled, not inventoried as present.
  **VERIFIED absent** — POC-02 must acquire it under administrator
  authorization like A03's Rust image.
- Proven stack available for the POC: Rust 1.100.1 + Tokio 1.54.2 +
  portable-pty 0.9.0 + libc 0.2.191 in the verified Bookworm image
  (`dac2e465…`), Axum/HTTP/WS/PTY/PIDFD mechanisms from A04–A09. **[RUNTIME]**
- No SurrealDB work of any kind has been done in this repository before
  this discovery: no schema, no migrations, no dependency. **[SOURCE]**

## 3. SurrealDB Version, Edition, Licensing

Examined 2026-12-14 against official sources:

| Item | Finding | Label |
|---|---|---|
| Latest tagged server release | `v4.0.2`, published 2026-12-04 (GitHub releases API) | VERIFIED |
| Rust SDK on crates.io | `surrealdb` **4.1.0**, updated 2026-12-08; `rust_version` metadata null on crates.io page | VERIFIED (version skew vs server tag is **UNVERIFIED** compatibility) |
| Documentation version | Docs serve `4.x` (last modified 2026-12-03…2026-12-10 per page) | DOCUMENTED |
| Core license (repo `LICENSE`) | **Business Source License 1.1**, Licensed Work “SurrealDB 3.0”, Change Date **2030-01-01** → Apache-2.0; Additional Use Grant: use permitted provided not as a “Database Service” (offering database functionality to third parties enabling them to create/manage schemas/tables) | VERIFIED (license text) |
| Enterprise edition | Separate binary; requires licence key/file to start; adds SurrealDS distributed storage, horizontal/multi-zone scaling, audit logging, FIPS crypto, support contract. Community and Enterprise share core/SDK/schema semantics per vendor docs | DOCUMENTED |
| What Community single-node gives Agent HQ | One server process, SurrealKV persistence, full SurrealQL/transactions/indexes described in §4–§9 | DOCUMENTED |

**Licensing assessment.** Agent HQ would embed/use SurrealDB as its own
internal product database on one server; it would not offer SurrealDB as a
database service to third parties. On a plain reading that sits inside the
BSL Additional Use Grant. Two cautions must be carried into POC-02 as
explicit checks, not silently assumed away: (a) confirm the exact grant
text for the *pinned* 4.x binaries actually deployed (license files can
differ per major version — the repo `main` LICENSE read here names
“SurrealDB 3.0” while releases are 4.x), and (b) confirm that internal
multi-user product use (several human teammates of one organisation) does
not cross the “third parties” line on the vendor's intended reading.
**INFERRED** low risk for the intended shape; **UNVERIFIED** as a legal
conclusion — this document is not legal advice.

## 4. Storage Engine Assessment

From official 4.x documentation:

- **SurrealKV** is the only on-disk engine in 4.x for Community single-node
  (`surrealkv://`); RocksDB was removed in 4.0 (`rocksdb://` accepted as a
  deprecated alias that converts data and warns). **DOCUMENTED.**
- **SurrealMX** is the in-memory engine; **SurrealDS** is the Enterprise
  distributed engine; TiKV is also listed. Transaction guarantees:
  snapshot isolation on **every** engine/deployment; the stronger
  `SERIALIZABLE` level only on SurrealMX and SurrealDS. **DOCUMENTED.**
- Durability of committed transactions on SurrealKV (fsync behaviour under
  power loss vs process kill) is **UNVERIFIED** — DB10 must distinguish
  process-kill survival from host-crash durability and must not conflate
  them.

**Design consequence:** the Agent HQ reservation invariant must be
implemented so it does **not** need serializable query semantics: use a
`UNIQUE` index on `(tenant_id, resource_id, slot)` plus conditional
revision updates (§7, §9). That mechanism is engine-independent.

## 5. Rust SDK Feasibility

Official Rust SDK (crates.io `surrealdb`, docs.rs 4.1.0 exists):

- Connect via WebSocket (`protocol-ws` is a default feature) or HTTP
  (stateless) or embedded (`kv-mem`, compiles the engine in — explicitly
  documented as slower first build / more memory; for a client-only
  Control Plane, leave it out). **[DOCUMENTED]**
- `Surreal::new(Ws(...))`, `signin`, `use_ns`/`use_db` selection; async
  API designed for `#[tokio::main]` usage. **[DOCUMENTED]**
- `db.transaction()` / manual BEGIN-COMMIT-CANCEL semantics map to the
  SurrealQL transaction model of §7; conflict errors are returned at
  commit and the documented contract is retry-the-transaction.
  **[DOCUMENTED; retry-safety of application logic is ours to prove in DB05]**
- Reconnection after server restart: SDK reconnect behaviour and live-query
  resumption are **UNVERIFIED** for the pinned pairing; treat connection
  loss as “state unknown, re-query” (same discipline as A09 QueryState).
- Parameterized queries exist in SurrealQL (`$param` binding via SDK);
  string-concatenated queries would reintroduce injection risk and are
  prohibited by design rule for POC-02. **[INFERENCE]**
- SDK maturity risk: the same vendor ships server, docs and SDK on one
  fast-moving 4.x line; version pinning of *both* server binary digest and
  SDK crate (with `--locked`) is mandatory, and DB01 exists precisely to
  catch pairing skew (4.0.2 server vs 4.1.0 SDK at discovery time).

**Assessment:** suitable as the primary adapter *subject to DB01/DB02
proof*. No second hand-rolled wire client and no second database adapter
should be built in parallel (blueprint also forbids building both now).

## 6. Proposed Schema (conceptual, minimal)

One database per tenant is the recommended isolation shape (§8); the schema
below is per-tenant. All tables `SCHEMAFULL` with `DEFINE FIELD … TYPE …
ASSERT …`; record ids are SurrealDB record ids scoped inside the tenant DB.

| Entity | Identity | Key fields | Unique / index | Mutability rules |
|---|---|---|---|---|
| `tenant` (config only, may live outside per-tenant DBs) | tenant slug | display_name, created_at | unique slug | owner-managed |
| `principal` (user/service) | record id | kind (human/service), display_name, auth_ref, disabled_at | unique auth_ref | no hard delete; disable only |
| `workspace` | record id | tenant_id (redundant, = DB), name, registered_path, created_by | unique (name) per DB | path changes are audited events |
| `resource` (resesteable thing: repo/session slot/host…) | record id | workspace_id, kind, label, capacity_state | unique (workspace_id, kind, label) | label/kind immutable after first reservation |
| `reservation` | record id | tenant_id, resource_id, slot (string/int), principal_id, idempotency_key, payload_hash, state (HELD/ACTIVE/RELEASED/EXPIRED), revision, expires_at, created_at, updated_at | **UNIQUE (tenant_id, resource_id, slot)** while in held/active states — implemented as a partial-unique pattern or a dedicated `reservation_claim` table holding exactly that tuple with state; see §7 | state transitions only via conditional update on revision (§9); slot/tenant/resource immutable |
| `work_item` | record id | workspace_id, title, objective, scope, revision, lifecycle state, owner_principal_id, created/updated | unique (workspace_id, title) NOT required; index on state+owner | title mutable; revision optimistic-locked |
| `execution` (one dispatched run) | record id | session_id (HQ), workspace_id, principal_id, generation, idempotency_key, payload_hash, state (A09 vocabulary), pid/starttime/sid when known | **UNIQUE (principal_id, idempotency_key)** | append-mostly; identity fields written once at EXECUTING |
| `audit_event` | record id (time-ordered) | ts, actor principal, action, entity kind/id, revision before/after, correlation ids, source | index (entity, ts) | **immutable, insert-only**; DB permissions deny UPDATE/DELETE for the app role |

Reference integrity: SurrealDB has no SQL-style foreign keys; references
are record-id fields (`resource_id`, `principal_id`, …). Integrity is
therefore enforced by (a) schemafull field types (`record<resource>`),
(b) `ASSERT` clauses checking referenced records exist at write time, and
(c) DB05/DB08-style negative tests — not assumed from the type system.
**[UNVERIFIED until DB03; design rule recorded here.]**

## 7. Reservation Concurrency Analysis

**Invariant:** one `(tenant, resource, slot)` claim ⇒ exactly one holder.

Candidate mechanisms, evaluated against the official transaction model:

1. **Check-then-insert in application code — REJECTED.** Under snapshot
   isolation both transactions read an empty reservation set and both
   insert; documented behaviour is that both statements succeed against
   their own snapshots. The blueprint already forbids relying on this.
2. **UNIQUE index — PRIMARY, database-guaranteed.** Officially documented
   (“A `UNIQUE` index is the way to make an insert happen exactly once”):
   both transactions insert against the same index key; the first commit
   wins, the second fails at `COMMIT` with a transaction-conflict error,
   and its retry then fails immediately with the unique-index error.
   Neither waits; neither silently merges. This guarantee is a property
   of the index key in storage, available on every engine including
   SurrealKV. The reservation design therefore puts the claim itself —
   a row in `reservation_claim(tenant_id, resource_id, slot, …)` with a
   UNIQUE index over the tuple — inside the same transaction as creating
   the `reservation` row, so a lost race rolls back both.
3. **`FOR UPDATE` locked reads — secondary.** Enrols named records in
   commit-time conflict detection on every engine (no blocking lock;
   the reader pays with a retry). Useful for revision-conditional
   transitions on an existing reservation row (§9). Does **not** cover
   decisions based on a query (“no reservation exists”), and an absent
   id is still registered — good for get-or-create on a known id, not a
   substitute for the unique claim.
4. **SERIALIZABLE isolation — strongest query semantics, unavailable on
   SurrealKV** (only SurrealMX/SurrealDS; on SurrealKV the statement fails
   with “not available on this datastore”). Designing the invariant to
   require it would silently force an in-memory or Enterprise engine.
   Rejected for the reservation path; may be used opportunistically
   elsewhere if the deployment later lands on MX/DS.

Retry discipline for the loser: transaction conflict → re-read in a fresh
transaction → unique error or conditional-update revision mismatch ⇒
classified `CONFLICT`, never a blind second insert attempt loop.

To be proven in POC-02 (DB04/DB05): with a **barrier-synchronised pair of
independent connections** (not threads sharing one), exactly one COMMIT
succeeds, the loser observes conflict-then-unique-error on retry, and the
final table contains exactly one claim row. Anything weaker (e.g.
“application checks first”) does not satisfy the invariant.

## 8. Tenant Isolation Analysis

Options: (i) shared DB + `tenant_id` column discipline, (ii) namespace per
tenant, (iii) database per tenant. SurrealDB namespaces/databases are
logical partitions with their own credentials and permissions; a database
user scoped to tenant DB gets no access to another tenant's DB by
construction, whereas in a shared DB the **database owner can read every
tenant's rows and isolation depends on every query filtering correctly** —
precisely the fragile discipline the mandate forbids relying on.

**Recommendation: one database per tenant** on the single server (cheap at
Agent HQ's scale — tens of tenants at most in the roadmap's candidate
workload), CP holds per-tenant DB credentials, Executor holds none
(consistent with A09's boundary: the Executor never touches the DB).
Cross-tenant operations are then impossible at the connection level, not
merely filtered. Shared-DB-with-tenant_id may be revisited only if
operational measurements prove per-DB overhead unacceptable, and then
only with DB-level permissions proven by DB06/DB07 negative tests using
non-owner scoped credentials — never with the root/db-owner account.

Negative scenarios that POC-02 must prove (all against a correctly scoped
credential, not the owner):
1. Tenant A reads tenant B's records ⇒ denied/empty.
2. Tenant A updates/deletes tenant B's records ⇒ denied.
3. Tenant A inserts a reservation referencing B's resource id ⇒ rejected
   (reference does not exist in A's database).

Cross-tenant transactions are not supported by design and none are needed
(there is no cross-tenant business invariant in the blueprints).

## 9. Revision and Idempotency

- **Optimistic revision:** every mutable entity carries `revision`
  (integer, starts 1). Updates are conditional:
  `UPDATE entity SET …, revision += 1 WHERE id = $id AND revision = $expected`;
  zero rows updated ⇒ stale writer detected (`REVISION_CONFLICT`), never a
  silent overwrite. On SurrealKV this composes with snapshot conflict
  detection; `FOR UPDATE` on the read side hardens read-modify-write.
- **Idempotency:** `execution`/`reservation` carry
  `(principal_id, idempotency_key)` UNIQUE plus stored `payload_hash`
  (following the A09 contract): same key+hash ⇒ recorded outcome;
  same key+different hash ⇒ conflict; key claimed in the same transaction
  as the effect it guards. Duplicate command delivery therefore cannot
  double-fire dispatch — the A09 ledger pattern, now DB-enforced.
- **Concurrent update:** two conditional updates with the same expected
  revision — exactly one commits (write-conflict or revision mismatch for
  the other); DB08 must prove lost-update detection with two independent
  connections.
- **Audit:** `audit_event` append-only (permissions deny update/delete for
  the application role), written in the same transaction as the change it
  describes wherever the change is DB-internal; external side effects
  (native dispatch) follow the A09 rule that the DB commit precedes them.

## 10. Restart and Durability

POC-02 verification procedure (DB10): create+commit marker entities with
known revisions in SurrealKV; `kill -9` the server process (process crash);
also test a clean shutdown/restart cycle; reopen with a fresh connection;
assert every committed record and revision is present and no
uncommitted/partial record appears. Host-crash durability (power loss) is
**not** provable inside the disposable container and remains a deployment
qualification item: the minimum storage contract to demand of the chosen
engine/configuration is fsync-on-commit semantics for SurrealKV data files,
verified by documentation plus the kill test — with any gap stated
plainly rather than smoothed over. In-memory (SurrealMX) deployments are
disqualified for the primary store by this section alone, regardless of
their serializable support.

## 11. Backup and Restore

Official mechanism (4.x docs): logical backup via `surreal db export`
(SurrealQL dump of namespaces/databases/schema/data, versionable and
diffable) and restore via `surreal db import` against a running instance;
docs recommend combining scheduled exports with storage/volume snapshots,
encrypting dumps at rest, keeping off-site copies, and testing full
restores regularly. Point-in-time recovery is **not** implicit in a single
export. **[DOCUMENTED]**

Conceptual runbook for POC-02 (DB11): export from the source instance →
record sha256 + record counts per table + unique-index sanity queries →
import into a fresh instance/database → re-run counts, tenant-isolation
negatives, reservation-uniqueness probe (retry the exact claim that
previously won; it must conflict), and revision checks → only then is the
restore “verified”. A restore that cannot reproduce the invariants is a
failed restore even if row counts match.

## 12. PostgreSQL Comparison

| Kriteria | SurrealDB | PostgreSQL | Risiko |
|---|---|---|---|
| Exclusive reservation | UNIQUE index + commit conflict detection proven in docs; engine-independent | UNIQUE index / exclusion constraints; mature, well-understood | SurrealDB: concurrency proof is younger; must pass DB04/DB05 on SurrealKV specifically |
| Transaction concurrency | Snapshot isolation everywhere; SERIALIZABLE only on MX/DS; FOR UPDATE optimistic | SSI serializable available; row locks; decades of operational semantics | SurrealDB: retries are the normal path; query-based invariants need FOR UPDATE care |
| Tenant isolation | Per-database credentials = hard boundary; shared-DB filtering is discipline-based | Same split available (per-DB vs RLS); RLS is mature | Comparable if per-tenant DBs chosen on both |
| Revision consistency | Conditional update + revision column (application-carried) | Same pattern, plus mature trigger/serializable ecosystem | Low either way; DB08 proves it |
| Rust SDK | Official SDK 4.1.0 (skew vs server 4.0.2 to verify) | SQLx mature, compile-time checked queries | SDK pairing risk is SurrealDB-specific |
| Persistent connection | WS long-lived connections; reconnect semantics UNVERIFIED | Mature pooling (sqlx pool) | SurrealDB reconnect/resume needs DB02 proof |
| Restart durability | SurrealKV file-backed; kill-test UNVERIFIED | WAL/fsync semantics extensively proven | Highest evidence gap — DB10 is a gate |
| Backup/restore | Logical export/import documented; PITR not implicit | pg_dump/WAL/PITR mature | SurrealDB restore discipline is younger |
| Operational complexity | Single binary, embedded option, one engine for docs+graph+search | Single binary + ecosystem; graph/search need extensions or app code | SurrealDB simpler operationally at this scale |
| Licensing | BSL 1.1 (Additional Use Grant; Apache 2.0 change date 2030); Enterprise separate licence for DS/cluster features | PostgreSQL License (permissive, unencumbered) | BSL is a real, manageable constraint — see §3 |

**Fallback triggers (from blueprint, unchanged):** failure to prove
exclusive reservation, tenant isolation, durability/restore, or SDK
operability in POC-02 measurements ⇒ PostgreSQL+SQLx, decided by Aris on
that evidence. Nothing in current documentation pre-empts actually running
DB04/DB05/DB10 first.

## 13. POC-02 Test Matrix (DB01–DB12)

Common fixture: administrator-run disposable container from the verified
Rust Bookworm image plus the pinned SurrealDB server binary/image acquired
under separate authorization; two independent SDK connections (separate
processes where the contract requires it); barrier synchronisation via
ready-files/pipes, never sleeps as state proof.

| ID | Setup | Steps | Expected | Failure condition | Evidence |
|---|---|---|---|---|---|
| DB01 compatibility | Server vX + SDK vY pinned | connect, ping, simple query | compatible pair or documented incompatibility | handshake/version errors | versions + transcript |
| DB02 persistent connection | Server + one long-lived WS connection | idle period, queries interleaved with server restart | reconnect semantics measured; no silent state loss | hangs, silent wrong answers | timeline log |
| DB03 strict schema | SCHEMAFULL tables | insert invalid types/unknown fields/missing required; valid insert | invalid rejected, valid accepted | invalid persisted | error codes |
| DB04 exclusive reservation | Unique claim table | single insert of claim | success | error on valid claim | record dump |
| DB05 concurrent reservation | Two independent connections, barrier-synchronised | both insert same (tenant,resource,slot) in transactions, both commit; loser retries | exactly one commits; loser conflict→unique-error; exactly one claim row | two winners, or duplicate rows | both outcomes + final table |
| DB06 tenant read isolation | DBs for A and B, scoped creds | A queries B's db/records | denied/empty | any B data legible to A | transcripts |
| DB07 tenant write isolation | same | A updates/deletes/inserts referencing B | denied | any cross-tenant mutation | transcripts + B unchanged |
| DB08 revision consistency | one entity, two connections | both conditional-update same revision | exactly one succeeds; other REVISION_CONFLICT | lost update undetected | revisions before/after |
| DB09 idempotency | execution row with (principal,key,hash) | submit twice same key+hash; once with different hash | same outcome replayed; conflict rejected | second effect created | ledger/record dump |
| DB10 restart recovery | committed markers on SurrealKV | kill -9 server; restart; fresh connection verify | all committed data+revisions present; nothing partial | missing/rolled-back committed data | pre/post dumps |
| DB11 backup/restore | DB10 dataset | export → fresh instance import → counts, uniqueness probe, tenant negatives | invariants reproduced | count/constraint drift | hashes, counts, probe results |
| DB12 licensing/version record | — | record binary version, digest, licence text of pinned build | complete provenance filed | missing/ambiguous licence | manifest |

## 14. Risks and Blockers

1. **Version skew (DB01 gate):** SDK 4.1.0 vs latest tagged server 4.0.2 —
   compatibility is UNVERIFIED until run; pinning strategy must be decided
   from DB01 evidence, not assumed.
2. **Isolation ceiling on SurrealKV:** no SERIALIZABLE; invariant design
   must avoid query-based decisions (unique-claim pattern instead). Any
   future invariant that fundamentally needs serializable range reads
   reopens the engine/edition question.
3. **Durability evidence gap:** kill-test proves process-crash survival
   only; host-crash/power-loss behaviour of SurrealKV in the deployed
   configuration remains a qualification item beyond the container POC.
4. **Licensing interpretation:** BSL Additional Use Grant fits internal
   product use on a plain reading; the pinned build's licence text and the
   multi-user product shape should be confirmed in writing before
   production commitment (not a POC blocker).
5. **Ecosystem maturity:** operational knowledge (backup tuning, upgrade
   procedures, failure modes) is thinner than PostgreSQL's; the POC must
   measure upgrade/restart/backup behaviour, not just happy paths.
6. **Binary acquisition is administrator-gated** exactly like A03's image:
   no SurrealDB binary/image exists in the current environment, and this
   discovery authorizes neither download nor installation.

## 15. Final Technical Recommendation

**CONDITIONAL GO — SurrealDB**, for the Community single-node SurrealKV
deployment shape, subject to POC-02 proving DB01, DB04/DB05 (exclusive
reservation with two connections), DB06/DB07 (tenant isolation with
per-tenant databases and scoped credentials), DB10 (kill-and-restart
durability), and DB11 (restore reproduces invariants) on the exact pinned
server+SDK pair. The reservation design must be the UNIQUE-claim pattern
(§7), because it is the only mechanism that is database-guaranteed on
SurrealKV without serializable range semantics. If any of DB04/DB05/DB10
fails, the recommendation flips to PostgreSQL per the pre-agreed trigger —
no further SurrealDB-specific investment should be made to rescue a failed
invariant with application-level discipline.

## 16. Sources and Evidence

- Repository blueprints/roadmap/handbook (read this session): D05/D11
  decisions, §2.2–2.4 architecture, POC-02 criteria, G03 gate, fallback
  trigger text. **[SOURCE — in-repo]**
- crates.io API for `surrealdb` (4.1.0, updated 2026-12-08) and GitHub
  releases API for `surrealdb/surrealdb` (latest `v4.0.2`, 2026-12-04),
  checked 2026-12-14. **[VERIFIED]**
- Repository `LICENSE` (BSL 1.1, Licensed Work “SurrealDB 3.0”, change
  date 2030-01-01, Apache-2.0 thereafter). **[VERIFIED text; application
  to Agent HQ is INFERRED]**
- Official docs (surrealdb_version 4.x, modified 2026-12-03…10):
  Transactions (snapshot isolation, commit conflict detection, UNIQUE
  index exactly-once semantics, FOR UPDATE locked reads, SERIALIZABLE
  availability by engine), File-backed/SurrealKV single-node (RocksDB
  removed in 4.0), Enterprise licensing/edition split, Backups &
  recovery (export/import, no implicit PITR), Rust quickstart (WS/HTTP/
  embedded transports). **[DOCUMENTED]**
- Local environment: `surreal` binary absent; Docker present; image
  inventory from A01–A09 evidence chain. **[VERIFIED]**
- Explicitly **not** evidenced anywhere in this document: any runtime
  behaviour of SurrealDB. Every runtime claim above is tagged
  UNVERIFIED and assigned to a DB01–DB12 test.

## 17. Git and File Inventory

- This discovery created exactly one new file:
  `poc/e01/poc-02-surrealdb/AHQ-E01-POC02.1-FEASIBILITY-DISCOVERY.md`
  (this document, in a new directory).
- No source, `Cargo.toml`, lockfile, configuration, database, or
  infrastructure was created or modified. HEAD `ba0cf015…` unchanged;
  working tree shows only the pre-existing untracked `poc/` tree plus
  this new directory.
