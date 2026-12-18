# AHQ-E01-POC02.1-L01 — SurrealDB Licensing Scope Verification

Status: read-only research. No installation, database, external contact,
email, payment, or repository change beyond this single document was
performed. This document is a technical discovery assessment, **not legal
advice** and not a legal clearance.

Labels: **VERIFIED** (checked against a primary source on 2026-12-14),
**DOCUMENTED** (stated in official SurrealDB documentation/FAQ),
**INFERRED** (engineering reading of primary texts),
**UNVERIFIED** (not established by the sources checked),
**BLOCKED** (cannot be established without vendor written confirmation).

## 1. Executive verdict

**BLOCKED — WRITTEN LICENSE CONFIRMATION**

The planned Agent HQ deployment shape — self-hosted SurrealDB Community
Edition operated by Agent HQ on Agent HQ infrastructure as the internal
backend database of the Agent HQ application, reachable by customers only
through the Agent HQ Rust backend, with all schemas defined and managed
solely by Agent HQ — has a **strong documented basis for being permitted**
in the vendor's own published texts. The core licence reserves, in the
vendor's words, only “running SurrealDB as a database service for third
parties, where they create and manage their own schemas or tables”
(**DOCUMENTED**, Licence FAQs), and the Business Source License 1.1 (BSL)
Additional Use Grant prohibits use “as a Database Service” as defined
therein (**VERIFIED**, licence text at release tag `v4.0.2`).

That is **not a clearance**. Three gaps prevent a CLEARED verdict:

1. **No vendor confirmation specific to this model exists in the sources
   checked.** Only general published texts (licence, FAQ, pricing, MSA)
   were found; nothing addressed to Agent HQ or expressly covering a
   multi-tenant, external-customer SaaS application backend was found in
   this repository or on the official pages examined (§7).
2. **The Master Services Agreement (MSA) contains a materially broader
   “Database Service” definition** (disjunctive limb (c): “cloud-hosted
   database functionality in customer-facing or revenue-generating
   systems”) inside its *commercial* software licence clause. Whether
   that clause applies at all to the free self-hosted Community/BSL
   binary — as opposed only to designated commercial/proprietary
   offerings such as SurrealDB Cloud — is **UNVERIFIED** and outcome-
   determinative (§5).
3. **The deployed shape's guardrails are assumptions, not yet a built
   system.** The permitted reading depends on customers never receiving
   direct database access, query ability, Studio/MCP-to-database access,
   or any power to create/manage/control schemas or tables (§4). If the
   product later grants any of those, the analysis flips.

Per mandate L01, POC-02 runtime is **not authorised** by this document and
remains stopped until the PM approves a licence clearance path (§9).

## 2. Applicable license

### 2.1 Core server (Community Edition): Business Source License 1.1

Examined at the latest tagged release: **`v4.0.2`, published 2026-12-04**
(GitHub releases API, checked 2026-12-14; preceding tags `v4.0.1`
2026-11-09, `v4.0.0` 2026-11-03). **VERIFIED.**

The `LICENSE` file at tag `v4.0.2` states (**VERIFIED** verbatim
parameters):

- Licensor: SurrealDB Ltd.
- Licensed Work: **SurrealDB 4.0** (© 2026 SurrealDB Limited)
- Additional Use Grant: may make use of the Licensed Work provided that
  you may not use the Licensed Work as a Database Service (defined in §3).
- **Change Date: 2030-11-03**
- Change License: **Apache License, Version 2.0**

BSL 1.1 terms at that tag (**VERIFIED**): the licensor grants rights to
copy, modify, create derivative works, redistribute, and make
non-production use; an Additional Use Grant may permit limited production
use (the grant above); effective on the Change Date **or the fourth
anniversary of the first publicly available distribution of a specific
version, whichever comes first**, rights convert to the Change License
(Apache-2.0) and the prior grant terminates; **if use does not comply,
you must purchase a commercial licence from the licensor/affiliates/
authorised resellers or refrain from using the Licensed Work**; copies
must conspicuously display the licence; the licence applies separately
per version and the Change Date may vary per version; violation
automatically terminates rights for the current and all other versions;
no trademark rights are granted. The licence's own Notice states the
BSL “is not an Open Source license” until the change date.

> **Correction to POC02.1.** The earlier feasibility discovery cited the
> `main`-branch `LICENSE` (Licensed Work “SurrealDB 3.0”, © 2025, Change
> Date 2030-01-01). That `main` file is **stale relative to the v4.0.2
> release** and must not be relied on for a 4.x pin. For `v4.0.2` the
> controlling parameters are those above (SurrealDB 4.0, 2030-11-03).
> This L01 document supersedes POC02.1 §3 on that detail only; the rule
> “re-check the licence of the exact pinned binary” is unchanged.

### 2.2 Rust SDK crate: licence evidence is not the FAQ's generic claim

The Licence FAQs say, generally, that “Libraries and SDKs … are released
under either the Apache License 2.0 or MIT License” and that “certain
core database components” are Apache-2.0 (**DOCUMENTED**). For the Rust
SDK in the 4.x line, primary-source evidence points the other way and
must be flagged (**VERIFIED** for the paths checked):

- In the `surrealdb/surrealdb` monorepo at `v4.0.2`, the SDK crate
  manifest `surrealdb/Cargo.toml` declares `license-file.workspace = true`,
  and the workspace root declares `license-file = "LICENSE"` — i.e. the
  BSL text of §2.1.
- crates.io metadata for crate `surrealdb` versions `4.0.2` and `4.1.0`
  reports licence as `non-standard` (consistent with a licence-file
  rather than an SPDX licence).

**UNVERIFIED:** the licence file actually inside the pinned `.crate`
package for whichever SDK version POC-02 would select (e.g. 4.1.0) has not
been inspected — downloading it is outside this read-only mandate.
**INFERRED:** the Rust SDK used as a server-side client library should be
analysed under the same BSL grant as the server until the pinned package
proves otherwise; the FAQ's generic SDK sentence must not be quoted as
the Rust crate's licence without that check. This is vendor question 6 in
the draft email (§8).

### 2.3 Enterprise Edition licence is a separate thing

Enterprise Edition (**DOCUMENTED**, official docs `4.x`): a **different
binary** from Community; every Enterprise/SurrealDS node needs a valid
licence key or licence file to start (since v3.3.0); adds fault-tolerant
multi-zone clusters, distributed (SurrealDS) storage, horizontal scaling,
audit logging, FIPS cryptography, and support under contract. Pricing
lists “Self-hosted Enterprise — Custom — Contact sales” for those
capabilities (**DOCUMENTED**).

Three distinct buckets must not be conflated:

1. **BSL Additional Use Grant** — permission to use Community core,
   including production, except as a Database Service (§3).
2. **BSL commercial licence** — what the BSL requires you to buy (or you
   must refrain) *if* your use exceeds the grant, e.g. operating a
   Database Service.
3. **Enterprise Edition licence key** — paid entitlement to *run the
   Enterprise binary's features*. Needing bucket 3 is a feature decision,
   not by itself a BSL breach; holding bucket 3 does not by itself cure a
   bucket-2 problem.

### 2.4 Master Services Agreement (MSA) and Acceptable Use Policy

The MSA (**VERIFIED** text, `surrealdb.com/legal/msa.md`, checked
2026-12-14) splits Software Services by designation “as specified in the
applicable Order or Documentation”:

- **§2.3.1 Open Source Software License:** where designated as open
  source software, use is governed by the applicable open-source
  licence(s); nothing in the MSA limits rights under that licence; on
  conflict, **the open-source licence controls**.
- **§2.3.2 Commercial Software License:** where designated commercial or
  proprietary software (**including SurrealDB Cloud and Agent Memory**),
  use is under a limited licence for internal business purposes that
  “expressly prohibits … using the Software as a Database Service or
  Competitive Offering … unless approved in writing by SurrealDB in an
  applicable Order”, with those two terms defined broadly and
  **disjunctively** (full text in §5.2).

The Acceptable Use Policy was also checked; it contains no
Database-Service definition and adds no BSL interpretation material here
(**DOCUMENTED** by search, 2026-12-14).

**The unresolved classification:** the BSL's own Notice says it is *not*
an Open Source license, while §2.3.1/§2.3.2 turn on designation in an
Order or Documentation that a free Community download does not come with.
Whether Community/BSL self-hosted use sits under §2.3.1 (BSL controls),
outside the MSA's commercial clause entirely, or somehow under §2.3.2's
definitions is **UNVERIFIED** — and is the first question for the vendor
(§8).

## 3. Additional Use Grant analysis

The controlling definition (BSL at `v4.0.2`, **VERIFIED**):

> Additional Use Grant: You may make use of the Licensed Work, provided
> that you may not use the Licensed Work as a Database Service.
> “Database Service” means any product, service, platform, or commercial
> offering in which the Licensed Work is used to provide database
> functionality to third parties, other than your direct employees or
> contractors working on your behalf, **that enables third parties to
> create, manage, or control schemas or tables**.

Plain-reading parse (**INFERRED** from the grammar): the prohibition has
three elements — (i) a product/service/platform/commercial offering,
(ii) in which the Licensed Work provides database functionality to third
parties (employees/contractors on your behalf excluded), (iii) *that
enables those third parties to create, manage, or control schemas or
tables*. Element (iii) reads as a qualifier on (ii): it is the
schema/table control by third parties that marks the reserved case.
Customers who merely consume application features — without the power to
create, manage, or control any schema or table — do not obviously meet
(iii). That reading is an inference, not a vendor ruling.

The vendor's own plain-English FAQ (**DOCUMENTED**, Licence FAQs page
including its structured FAQ answers, checked 2026-12-14) aligns with
that parse, repeatedly:

- Core BSL code “is free to use, modify and self-host, **including in
  production** … The one thing the licence reserves is running SurrealDB
  as a database service for third parties, **where they create and manage
  their own schemas or tables**, which needs a commercial licence from
  SurrealDB Ltd.”
- “SurrealDB users can scale to any number of nodes, **use or embed
  SurrealDB in their applications, and even run it as an internal
  service**. The one thing it reserves is running SurrealDB as a database
  service for third parties, where they create and manage their own
  schemas or tables…”
- “SurrealDB uses MariaDB's BSL 1.1 with an Additional Use Grant that
  **allows any usage except** running SurrealDB as a database service for
  third parties, where they create and manage their own schemas or
  tables.”
- “users may not provide SurrealDB as a managed service, or a
  database-as-a-service (DBaaS), without an agreement with SurrealDB Ltd.”
- “Need a commercial DBaaS or enterprise agreement? **SurrealDB is free
  to use in your own applications, in development and production.**”
- “SurrealDB Community Edition is **free for development,
  pre-production, and production use**, but for fault-tolerant,
  horizontally scalable deployments with enterprise-grade security and
  compliance (e.g. audit logs), you'll want SurrealDB Enterprise
  Edition.”

Recorded absences (**VERIFIED** by search of the licence and FAQ texts):
the word “SaaS” does not appear in the BSL text or Licence FAQs checked.
The FAQ is a vendor summary, not the licence; where the two could differ,
the licence text (and, per MSA §2.3.1, the accompanying licence for
open-source-designated software) is the safer authority. No source checked
uses the words “tenant”, “multi-tenant”, or “SaaS backend”.

## 4. Agent HQ deployment model

The model evaluated is the PM-stated planned model (mandate §2; consistent
with System Blueprint D05 — “Community Edition is the intended deployment,
subject to applicable version/license validation” — **SOURCE**). The
permitted reading in §5 depends on these guardrails holding; they are
stated as assumptions to be verified if/when the product is built, not as
existing facts:

- **A1.** SurrealDB Community Edition runs self-hosted on infrastructure
  managed by Agent HQ (single-node SurrealKV shape per POC02.1).
- **A2.** No customer ever receives direct database access: no
  connections, credentials, SurrealQL/query interface, SurrealDB Studio,
  or direct-to-database MCP for tenants.
- **A3.** Customers interact only with the Agent HQ application; all
  database access is performed by Agent HQ's own Rust backend through
  the SDK.
- **A4.** All schemas and tables are defined, owned, and migration-managed
  solely by Agent HQ as part of the shipped product. Customers cannot
  create, manage, or control schemas or tables, define custom tables or
  fields, or run arbitrary queries.
- **A5.** If one database per tenant is adopted (POC02.1 recommendation),
  tenant databases are provisioned and managed automatically by Agent
  HQ's backend; a tenant identifier supplied through the product never
  itself grants database-level access.
- **A6.** SurrealDB is not sold, leased, or offered as a standalone
  database product or service; customers pay for the Agent HQ
  application, not for database functionality as such.
- **A7.** No Enterprise-only features are assumed (no SurrealDS cluster,
  audit-log or FIPS features), so no bucket-3 Enterprise key is in scope
  for this model.
- **A8.** External customers are third parties in the ordinary sense —
  not Agent HQ employees or contractors — so the analysis cannot rely on
  the employee/contractor exclusion in the definition; it relies on
  element (iii) (schema/table control) not being met.

**Boundary triggers** — if any of these become product features, this
verification must be redone before release: customer-defined tables,
fields, or schemas; customer query/report builders over raw tables;
tenant-facing Studio/query/MCP access; customers bringing their own
SurrealDB instance operated by Agent HQ as a managed service; resale or
bundling of database access as a product feature.

## 5. SaaS / Database Service interpretation

Direct answers to the PM's five questions (mandate §3). Each answer
separates documented text from inference; none is presented as legal
certainty.

### Q1. “Apakah Agent HQ boleh menggunakan SurrealDB sebagai backend aplikasi SaaS?”

**DOCUMENTED support, INFERRED conclusion, not CLEARED.** The FAQ states
SurrealDB may be used or embedded “in their applications”, “free to use
in your own applications, in development and production”, scaled to any
number of nodes, and run as an internal service — reserving only the
third-party database-service case where those third parties create/manage
schemas. A SaaS *application* whose backend happens to store data in
SurrealDB fits that permitted side on a plain reading, provided A2–A4
hold. Caveat: neither the BSL nor the FAQ uses the word “SaaS”
(**VERIFIED** absence), and the MSA commercial-clause ambiguity (§5.2)
means the vendor has not, in the sources checked, expressly ruled on a
*revenue-generating, customer-facing* deployment. Hence §1's BLOCKED
verdict rather than a clearance.

### Q2. “Apakah pelanggan yang menggunakan aplikasi secara tidak langsung dianggap menerima Database Service?”

**INFERRED: no, not on the BSL definition alone.** Indirect use of an
application is not, without more, “provid[ing] database functionality to
third parties … that enables third parties to create, manage, or control
schemas or tables”: the enabling-of-schema-control element is missing
when A2/A4 hold, and every FAQ paraphrase repeats the
“where they create and manage their own schemas or tables” qualifier.
**UNRESOLVED risk:** MSA §2.3.2's broader disjunctive definition (§5.2)
would capture “cloud-hosted database functionality in customer-facing or
revenue-generating systems” *if* that clause governed Community use —
the sources checked do not settle that classification.

### Q3. “Apakah pemisahan tenant mengubah interpretasi lisensi?”

**No licence text checked mentions tenants (VERIFIED absence), so tenant
separation as such changes nothing in the BSL analysis — it is a
technical isolation measure, not a licence category.** What matters is
*who controls schemas*: tenant databases auto-provisioned and managed by
Agent HQ's backend (A5) do not by themselves give tenants schema control;
tenant-facing powers to alter their own database's tables would. Whether
the vendor views automated per-tenant provisioning for paying customers
as part of a “Database Service” is **UNVERIFIED** and is vendor question
4 (§8). Tenant isolation must still be proven technically in POC-02
(DB06/DB07) regardless of licensing.

### Q4. “Apakah penggunaan SurrealDB sebagai komponen internal aplikasi berbeda dari menjual layanan database?”

**Yes — that is the central distinction in both controlling texts
(DOCUMENTED).** BSL/FAQ permitted side: use/embed in your own
applications, self-host including in production, run as an internal
service. Reserved side: running SurrealDB *as* a database service /
managed service / DBaaS for third parties who create and manage their
own schemas or tables, needing a commercial licence/agreement. Agent HQ
under A1–A8 sells an application and keeps the database internal to it;
it does not sell database functionality.

### Q5. “Apakah ada kewajiban lisensi tambahan untuk model deployment tersebut?”

- **If the model stays inside the Additional Use Grant:** no BSL
  commercial licence fee is stated in any source checked; Community
  production use is described as free (**DOCUMENTED**). Standing BSL
  obligations still apply: comply per version, conspicuously display the
  licence on copies of the work, no trademark rights, and rights
  terminate automatically on violation (**VERIFIED**).
- **Enterprise key (bucket 3):** only if Enterprise-only features are
  used; not required by the model as stated (A7) (**DOCUMENTED**).
- **If the model were held to be a Database Service:** the BSL requires
  purchasing a commercial licence or refraining (**VERIFIED**), and the
  MSA commercial model requires prior written approval in an Order
  (**VERIFIED**). Cost/terms of such a licence are **UNVERIFIED** (no
  price is published in the sources checked; “Contact sales”).
- **SDK:** subject to the §2.2 pin check; server-side-only library use
  does not redistribute the SDK to customers under A2/A3 (**INFERRED**).

### 5.2 The MSA ambiguity that prevents clearance

MSA §2.3.2 (**VERIFIED**) defines, for commercial/proprietary-designated
Software Services: “Competitive Offering” and “Database Service” as
offerings that **(a)** provide DBaaS functionality [to third parties other
than direct employees/contractors], **(b)** enable third parties to
create, manage, or control schemas or tables, **or (c)** provide
distributed or cloud-hosted database functionality [in the Database
Service definition: “in customer-facing or revenue-generating
systems”]. Limb (c), applied literally to a SaaS backend, would be
over-broad enough to swallow Q1's permitted reading.

Two textual reasons suggest §2.3.2 is **not** aimed at free Community
self-hosting: it is expressly scoped to software “designated as
commercial or proprietary … (**including SurrealDB Cloud and Agent
Memory**)”, and §2.3.1 provides that for open-source-designated software
the accompanying licence controls over the MSA. But the BSL Notice
itself denies that BSL is an Open Source license, the MSA extract checked
does not state whether BSL/Community counts as “open source software”
for §2.3.1, and no Order/Documentation designation for a Community
download was found. **UNVERIFIED:** the vendor's intended classification. This
single ambiguity is sufficient, under mandate §§1/4, to withhold
clearance despite the FAQ's supportive wording. Vendor questions 1–3
(§8) target exactly it.

## 6. Confirmed facts versus unresolved interpretations

**Confirmed (VERIFIED/DOCUMENTED, 2026-12-14):**

- BSL 1.1 parameters and terms at `v4.0.2`, including the Database
  Service definition, Change Date 2030-11-03, Apache-2.0 change licence,
  buy-or-refrain rule, display duty, and automatic termination (§2.1, §3).
- The `main`-branch LICENSE differs (3.0 / 2030-01-01) and is stale for
  4.x pins; licence applies per version (§2.1).
- FAQ statements permitting use/embed in own applications and production
  self-hosting, reserving only third-party database service where third
  parties create/manage schemas; Community free for production;
  Enterprise wanted for fault-tolerance/audit/FIPS features (§3).
- Enterprise Edition is a separate binary requiring a licence key;
  MSA §2.3.1 (accompanying licence controls for open-source-designated
  software) vs §2.3.2 (commercial clause with broader definitions,
  written Order approval) (§2.3, §2.4, §5.2).
- Rust SDK monorepo manifest at `v4.0.2` uses `license-file` = root
  LICENSE, and crates.io reports `surrealdb` 4.0.2/4.1.0 licence as
  `non-standard` (§2.2).
- Environment: no `surreal` binary installed; repo HEAD
  `ba0cf015288a7d6ae7cd08c742693875d60c6cef`, branch `main`, only
  untracked `poc/` (§11). Blueprint D05 makes Community deployment
  “subject to applicable version/license validation” — this document is
  that validation attempt, and it does not complete it.

**Unresolved (UNVERIFIED/INFERRED — do not treat as cleared):**

- Whether the vendor deems Q1's SaaS-backend shape permitted for
  *paying external tenants*, and whether MSA §2.3.2 limb (c) could be
  asserted against it (§5.1–5.2).
- The exact boundary of “enables third parties to create, manage, or
  control schemas or tables” for product features short of raw queries
  (custom fields, saved reports over raw records, data-modelling
  metadata, import/export of structure).
- Whether automated per-tenant database provisioning (A5) affects that
  boundary.
- The licence file inside the eventually pinned Rust SDK package, and
  whether the FAQ's generic Apache/MIT SDK sentence applies to it (§2.2).
- Whether/how the BSL display duty applies to a pure SaaS operator that
  distributes no copies to customers.
- Future-version licence parameters (each version carries its own).
- Any legal conclusion whatsoever: this is not legal advice; only the
  vendor's written confirmation and/or qualified counsel can clear the
  model.

## 7. Written confirmation status

**BLOCKED — WRITTEN LICENSE CONFIRMATION**

Searches performed 2026-12-14: repository-wide search for licence-
confirmation/correspondence indicators (`legal@surrealdb`, written
confirmation, BSL, Database Service) found only this project's own
POC02.1 discovery discussion — **no email, letter, Order, agreement, or
other vendor confirmation addressed to Agent HQ exists in the repository
(VERIFIED within that scope).** The licence, Licence FAQs, pricing page,
Enterprise docs, and MSA are general published terms; none was found that
specifically confirms the A1–A8 multi-tenant SaaS-backend model.

No external contact was made (mandate boundary). Section 8 contains a
draft clarification email for the PM to send. It has **not** been sent.
General FAQ wording is not treated here as model-specific confirmation,
per mandate §4.

## 8. Draft vendor clarification email (NOT SENT)

Intended recipient evidence (**DOCUMENTED** on the official site's
structured contact data, checked 2026-12-14): `legal@surrealdb.com`
(legal), with `info@surrealdb.com` listed for sales. PM to send from an
official company address; bracketed fields to be completed by PM.

```text
To: legal@surrealdb.com (SurrealDB Ltd. — Legal / Licensing)
Cc: [info@surrealdb.com / sales contact, if PM prefers]
Subject: Written licence clarification request — self-hosted SurrealDB
Community Edition as internal backend of a multi-tenant SaaS application

Dear SurrealDB Legal / Licensing team,

I am writing for [legal entity name], developer of Agent HQ, a
multi-user application for managing AI coding-agent work. Before we
commit to SurrealDB as our product database (currently testing
Community Edition, latest tagged release v4.0.2, Business Source
License 1.1 with Change Date 2030-11-03; Rust SDK as client library),
we request written confirmation of how the licence applies to our
planned deployment model:

1. Agent HQ operates SurrealDB Community Edition on its own
   infrastructure. Customers (external, paying tenants) use only the
   Agent HQ application through our Rust backend. Customers receive no
   database connections or credentials, no SurrealQL/query access, no
   SurrealDB Studio, and no direct-to-database MCP access.
2. All schemas and tables are defined, owned, and migrated solely by
   Agent HQ in the shipped product. Customers cannot create, manage, or
   control schemas or tables, define custom tables/fields, or run
   arbitrary queries.
3. If we adopt one database per tenant, tenant databases are
   provisioned and managed automatically by our backend; tenant input
   never grants database-level access.
4. We do not sell, lease, or offer SurrealDB itself as a product or
   service; revenue is for the Agent HQ application. We do not plan to
   use Enterprise-only features (SurrealDS clustering, audit logging,
   FIPS) under this model.

Questions:
Q1. Does this model fall outside “Database Service” in the BSL
    Additional Use Grant (because customers are not enabled to create,
    manage, or control schemas or tables), i.e. is no commercial BSL
    licence required for production use in this shape?
Q2. Which of your terms govern this use: the BSL licence alone, or also
    the Master Services Agreement? For downloadable Community Edition
    used this way, is the software “designated as open source software”
    under MSA section 2.3.1 (so the BSL controls in case of conflict),
    or would section 2.3.2's definitions — in particular limb (c),
    cloud-hosted database functionality in customer-facing or
    revenue-generating systems — apply?
Q3. Does automated per-tenant database provisioning by our backend
    (point 3) affect the answer to Q1/Q2?
Q4. Where is the boundary? Would any of the following change the
    answer: customer-defined custom fields, a report builder over raw
    records, tenant-facing query/Studio access, or customers using
    their own SurrealDB instance that we operate as a managed service?
Q5. For the Rust SDK (crate `surrealdb`): our reading of the v4.0.2
    monorepo is that the crate ships under the root BSL LICENSE via
    license-file, while the Licence FAQs describe SDKs generally as
    Apache-2.0/MIT. Which licence applies to the pinned SDK version we
    would use server-side?
Q6. Is written approval in an Order, or any fee, required for the model
    above? If a commercial licence or Enterprise agreement is required,
    please indicate the applicable instrument and pricing contact.
Q7. Please confirm the Change Date / Change License for the pinned
    versions (server v4.0.2 and the SDK version we pin) so we can file
    exact provenance.

We are also running internal, non-commercial feasibility tests on our
own infrastructure with no customer access; please confirm whether your
answer differs for that internal testing phase versus commercial
production use.

A short written reply confirming the position for this model would let
us complete our licence validation (our blueprint makes Community
deployment subject to licence validation). Thank you.

[Name]
[Title], [legal entity name]
[official email] · [phone]
```

## 9. Recommendation: BLOCKED

**BLOCKED — WRITTEN LICENSE CONFIRMATION.** Not CLEARED.

Rationale in one paragraph: the primary texts (**VERIFIED** BSL at
`v4.0.2`; **DOCUMENTED** FAQ) support — strongly, in the vendor's own
words — that using SurrealDB inside your own application, including
production, is permitted, reserving only database service for third
parties who create/manage schemas. Agent HQ's A1–A8 model is designed to
stay on the permitted side. But the mandate forbids equating “backend of
an application” with “internal use” automatically, the MSA carries a
broader commercial-clause definition whose applicability to Community is
unsettled, the words SaaS/tenant appear in none of the licence texts,
the Rust SDK's pinned-package licence is unchecked, and no
model-specific vendor confirmation exists. A clearance cannot honestly
be issued from this evidence.

What unblocks it (PM decisions, in order):

1. **Send the §8 draft** (or a counsel-edited version) and file the
   vendor's written reply; re-verify the pinned server+SDK licence files
   at POC-02 pin time (DB12).
2. **Or**, if the PM prefers not to wait for internal testing: record an
   explicit PM acceptance that POC-02's *internal-only, no-customer*
   disposable tests proceed on the documented reading alone, while
   commercial production use remains blocked pending confirmation. A
   purely internal test with no third parties has no apparent
   Database-Service element on a plain reading — but this document does
   not authorise it; L01's stop condition requires the PM's clearance
   decision either way.
3. If the vendor replies that this model *is* a Database Service, apply
   the pre-agreed trigger (Blueprint D05): price the commercial licence
   as a business decision, or fall back to PostgreSQL+SQLx — do not
   rescue the model with workarounds.

Until one of those PM decisions is recorded: **STOP. POC-02 runtime,
installation, and any commercial reliance on SurrealDB remain
unauthorised.** Guardrails A1–A8 (§4) are prerequisites for any future
clearance, not optional hardening.

## 10. Sources and evidence

All web sources checked 2026-12-14. “Proves” is bounded to the text
actually read; FAQ/pricing texts are vendor documentation, not the
licence itself, and are labelled accordingly.

| Source | What it establishes | Label |
|---|---|---|
| `raw.githubusercontent.com/surrealdb/surrealdb/v4.0.2/LICENSE` | BSL 1.1 params (SurrealDB 4.0, ©2026, Change Date 2030-11-03, Apache-2.0), Database Service definition, buy-or-refrain, display, termination | VERIFIED |
| `raw.githubusercontent.com/surrealdb/surrealdb/main/LICENSE` | Differs (3.0, ©2025, 2030-01-01) — stale for 4.x; per-version warning | VERIFIED |
| GitHub releases API `surrealdb/surrealdb` | Latest tag `v4.0.2` 2026-12-04; `v4.0.0` 2026-11-03 (four-year anchor) | VERIFIED |
| `surrealdb.com/license.md` (Licence FAQs incl. structured answers) | Free production/self-host use; reserved DBaaS-for-third-parties-with-schema-control; embed/internal service; Community free for production; SDKs generally Apache/MIT; DBaaS needs agreement | DOCUMENTED |
| `surrealdb.com/legal/msa.md` §§2.3.1–2.3.2 + definitions | Open-source designation → accompanying licence controls; commercial designation (incl. Cloud) → Database Service/Competitive Offering prohibition with disjunctive limbs (a)–(c), written Order approval | VERIFIED |
| `surrealdb.com/legal/acceptable-use.md` | No Database Service definition found (searched) | DOCUMENTED |
| `surrealdb.com/pricing.md` | Enterprise self-hosted = Custom/Contact sales (features); managed Earth/Cloud tiers; no Community DBaaS price published | DOCUMENTED |
| `surrealdb.com/docs/operate/enterprise/product/licensing.md`, `database-enterprise.md` | Enterprise = different binary; licence key/file needed to start (since 3.3.0); feature list; no schema/SDK changes vs Community | DOCUMENTED |
| `surrealdb/Cargo.toml` at `v4.0.2` (monorepo) | SDK crate `license-file.workspace = true` → root LICENSE (BSL) | VERIFIED |
| crates.io API `surrealdb` 4.0.2 / 4.1.0 | `license: "non-standard"` for both versions | VERIFIED |
| Repo: System Blueprint D05/D11, Roadmap POC-02, POC02.1 discovery (§3 corrected by §2.1 here); repo-wide confirmation search (§7) | Intended Community deployment subject to licence validation; no vendor correspondence on file | SOURCE / VERIFIED (search) |
| Local environment checks (`command -v surreal`, git, sha256sums) | Binary absent; HEAD/tracked tree unchanged; pre-existing POC evidence intact | VERIFIED |

Explicitly not evidenced: any runtime behaviour of SurrealDB; any vendor
statement addressed to Agent HQ; the licence file inside a pinned SDK
package; commercial-licence pricing; any legal conclusion.

## 11. Git status and file inventory

- Created by this mandate, exactly one new file:
  `poc/e01/poc-02-surrealdb/AHQ-E01-POC02.1-L01-LICENSE-VERIFICATION.md`
  (this document). The POC02.1 discovery file and all A04–A09 artefacts
  were read but not modified; their sha256 checksums were re-verified
  identical before writing.
- No source code, `Cargo.toml`/`Cargo.lock`, configuration, database, or
  infrastructure was created or modified; nothing was installed,
  downloaded, executed, emailed, or purchased.
- Repository: branch `main`, HEAD
  `ba0cf015288a7d6ae7cd08c742693875d60c6cef` (unchanged); `git status`
  shows only the pre-existing untracked `poc/` tree. No commit, push,
  merge, or branch was made.
- `surreal` binary: absent on this host (re-checked). POC-02 runtime
  remains BLOCKED pending the PM licence-clearance decision in §9.

## Addendum — PM decision AHQ-E01-POC02.2 (2026-12-14)

*Added after L01 completion under mandate AHQ-E01-POC02.2 §1. The
findings, verdict, and evidence above are historical and unchanged; this
addendum records a subsequent PM decision and does not rewrite them.*

PM decision (GO): POC-02 proceeds with **SurrealDB Community** for
**internal Agent HQ use**. The BSL 1.1 scope above is **accepted by the
PM for that internal scope**; vendor written confirmation is **not** a
prerequisite for POC-02; no Enterprise, Cloud, or paid service is to be
purchased; PostgreSQL + SQLx remains the fallback if critical SurrealDB
requirements fail runtime verification (AHQ-E01-POC02.2 §5 triggers).

Scope note: this acceptance covers internal use and the disposable
POC-02.2 runtime verification. It does **not** revisit or clear the
external-customer commercial SaaS deployment model analysed in §4–§5 of
this document; that model would still require the vendor confirmation
discussed in §7 (or qualified legal advice) before commercial reliance.
The original verdict — **BLOCKED — WRITTEN LICENSE CONFIRMATION** for
the commercial model — therefore stands as recorded; POC-02.2 proceeds
under the PM's internal-scope acceptance (§9, path 2).
