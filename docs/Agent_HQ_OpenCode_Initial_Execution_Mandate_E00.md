# OpenCode — Initial Execution Mandate: E00

**AHQ-MANDATE-E00-001 | 13 December 2026 | Prepared for explicit owner authorization**

**IMPORTANT:** This is a ready-to-send mandate, not an active authorization merely because it exists. Aris activates it by explicitly instructing OpenCode to execute E00. Do not start E01 or later epics under this mandate. If this file is only being read as context, do not execute it.

## 1. Objective

Establish the actual engineering baseline of the NEW Agent HQ repository before implementing backend or native runtime features. Produce one concise, evidence-backed E00 report that enables the next bounded technical feasibility mandate (E01). No redesign, implementation, speculative refactoring or deployment. This is a baseline verification, not an indefinite audit.

Target repository on the initial development machine: `/Users/aris/Documents/agent-hq-2`. Verify exact canonical path first. If unavailable or different, STOP and report; do not substitute another checkout. The older `/Users/aris/Documents/agent-hq` is explicitly rejected. DO NOT inspect, compare, import, merge, copy, or use that repo or its architecture, even for reference.

## 2. Authoritative inputs

Read the files supplied by Aris: Agent_HQ_Master_Product_Blueprint_v1.0.md (AHQ-MPB-001), Agent_HQ_Master_System_Blueprint_v1.0.md (AHQ-MSB-001), Agent_HQ_Master_Implementation_Roadmap_v1.0.md (AHQ-MIR-001), Agent_HQ_Engineering_Execution_Handbook_v1.0.md (AHQ-EEH-001), and this mandate. The System Blueprint was accepted in conversation; its draft label remains historical. Apply its explicit supersessions to Product Blueprint, especially server-hosted execution. Do not edit original files. If a reference is missing, identify it in report; do not invent its content. Continue safe independent checks, stop only affected scope if essential context absent.

Fixed baseline: React/TypeScript/Vite web frontend, all native runtimes on server in eventual architecture, Intelligent Session Management first; SurrealDB primary, PostgreSQL fallback only after decision; Rust stack candidate not proven. Codex via supported ChatGPT Plus, Claude Code official interactive CLI only, OpenCode existing permitted configuration. No extra inference charges, paid fallback or credential extraction. Required future capabilities: shared project knowledge, provider-native skills management, Smart Agent Memory, Self Improvement for each agent, Anti-Slop, actual inter-agent consultation/cross-check. Preserve Office/Communication/Multi-Agent, three floors, art, character refinement, one-row Unified HUD, Adaptive Control Dock and independent conversation panel. No user-facing demo/fake live state. Do not implement any of these requirements in E00.

## 3. Scope and explicit permissions

Upon activation, E00 authorizes read-only inspection of the target repo and supplied documents, read-only Git checks, inspection of existing local tool/version availability, and execution of existing non-destructive deterministic engineering checks ONLY when their side effects are understood and confined to ordinary disposable build/test output within the repo or designated temporary directory. No new live model calls or new native sessions required; your existing authorized OpenCode session is the executor. You may maintain your native todo and report in the conversation. Do not create tracked documentation, modify source, configuration, lockfiles, test assertions, assets or Git state under this mandate. If a persistent report is needed, return its full Markdown content in conversation; repo file creation needs separate permission. Record unavoidable generated output; do not clean user files.

Explicitly prohibited: git init/commit/stage/branch/worktree/stash/reset/checkout/clean/merge/pull/fetch/push; dependency installation or upgrade; global tools/runtime install; start external services/DB, write non-disposable or disposable DB, access VM/server, production systems or provider secrets; make external network calls; modify `.env`, native auth, hooks, skills or MCP configuration; start paid inference or any alternate model/API; inspect rejected repository; change architecture, roadmap, scope or user work. Do not read or print secret values. If a check requires any prohibited operation, mark Not Run or Blocked and explain; do not work around the restriction. No browser test requiring network, unauthorized server or dependency install. Existing loopback-only disposable test harness may run only if inspected and safe; terminate only processes you started. No background work after report.

## 4. Execution procedure (E00.01–E00.05)

### Step 0 — Preflight and todo

Create/update native todo immediately: verify exact repo; Git baseline; frontend/module/assets/dependency inventory; inspect/run safe existing checks; compare baseline vs authoritative blueprint; summarize remaining work and evidence; final state/report/stop. Update status as work progresses. Verify path with `pwd` and canonical path tooling (e.g. `pwd -P`); do not follow an unexpected symlink outside target. Record OS/available tooling versions without exposing secrets. If wrong repo STOP.

### E00.01 — Repository inventory & Git baseline

Check whether target is its own Git checkout (not a parent repository) using read-only commands when Git exists: `git rev-parse --show-toplevel`, `git status --short`, `git branch --show-current`, `git rev-parse HEAD`, `git log -5 --oneline`. If no Git, record exact evidence and don't initialize. Record branch, HEAD, local uncommitted/untracked changes, known upstream metadata if already present locally (no network). Distinguish user's existing changes from generated test output. Do not assume prior Git checkpoint occurred. Review relevant top-level files and structure, avoid giant caches and unrelated personal files. No secret contents. State current repository status and evidence.

### E00.02 — Frontend, assets & dependencies

Inspect actual package manifest, lockfile, TS/Vite/test config, src/public/assets structure, components/state/contracts/helpers, scripts and test suites. Inventory existing Office, Communication, Multi-Agent, HUD/Dock, character/environment, floor navigation/camera, conversation/transcript/composer, request handling and any backend/native connectors. For each major capability: Implemented/Partial/Missing/Not Verified with file/symbol references and basis (static code vs actual execution). Distinguish local fixture/simulation from actual provider data. Check no demo selector or fake LIVE in user-facing baseline; do not change code. Record whether prior character/environment refinement is evidenced, unknown or incomplete; don't redo existing work. Inspect dependency versions and scripts locally; no vulnerability scan requiring network or changes. Identify any actual backend, DB, runtime integration only if observed; do not infer from folder names.

### E00.03 — Existing tests & regression baseline

Inspect exact package scripts and commands before execution, including pre/post hooks, output paths, test fixtures and network/secret/DB effects. If installed dependencies exist and safe, run relevant existing lint, strict TypeScript check, unit/component tests, build, and existing offline browser tests where safe. Do not assume `npm run test` or install packages. Prefer non-writing check modes. Existing build output only if disposable and not user tracked. Record exact command, environment, exit code, pass/fail/skipped count if output provides it, duration if measured, and minimal useful log evidence. If browser harness is absent or requires setup, mark Not Run. Do not fix failures, skip assertions, rewrite scripts, fake results, or claim all tests passed when subset ran. Historical 58-test closure is not current proof. Record whether known UI widths/one-row layout, floor controls, responsive behavior, reduced motion and mode continuity were actually exercised; distinguish screenshots or static reading from interaction evidence.

### E00.04 — Blueprint & engineering documentation consistency

Read supplied authoritative docs and inspect existing repo docs/AGENTS.md/CLAUDE.md if present. Locate where authoritative inputs currently reside, identify missing docs and contradictions affecting immediate E01/E02 only. Do not create new docs or duplicate blueprints. Verify explicit baseline constraints against actual implementation; gap between prototype and target is expected, not automatically a defect. Map remaining work to existing E00–E18; do not create new roadmap. Codex primary for technical documentation and Anti-Slop, but OpenCode may collect factual baseline and flag questions; no need to launch other agents. If independent Codex assessment is required later, provide bounded handover instead of claiming it occurred.

### E00.05 — Baseline Anti-Slop assessment

Identify only material, evidence-supported issues relevant to safe progression: wrong repo, conflicting changes, missing required test prerequisites, broken baseline, fabricated live data, accidental security exposure, contradictory authoritative doc, or unexpected existing implementation that affects POC. Separate blocker from non-blocking gaps and suggestions. Existing simulated UI fixtures are not live integration. Do not report future planned capabilities as failures simply because not yet implemented. No style preferences, arbitrary code size targets or sweeping quality score. No repeat audit or remediation under E00. If blocker discovered, preserve evidence and stop affected work; finish unaffected permitted checks when safe.

## 5. Required final report (deliver in conversation)

Use one Markdown report; concise but sufficient to reproduce findings.

1. Executive result: `BASELINE ESTABLISHED — READY FOR E01 MANDATE`, `BASELINE ESTABLISHED — BLOCKERS`, or `BLOCKED — BASELINE NOT ESTABLISHED`. This is readiness recommendation, not owner acceptance.
2. Target path and environment; Git status, exact HEAD or absent Git, initial/final dirty-tree summary.
3. Capability inventory table: capability | actual status | path/symbol | evidence type | limitation. Include frontend modes/art/HUD/Dock/conversation, fixtures vs real, runtime/backend/DB, existing test coverage, refinement status.
4. Verification table: exact command | actual exit/status | result/count if observed | evidence | reason for Not Run. No test count invention.
5. Document/decision consistency: present/missing authoritative references, material contradictions, supersessions; proposed placement only.
6. Blockers and non-blocking gaps (separate). State severity, evidence, impact and recommended resolution, not unsolicited remediation.
7. E00.01–E00.05 and G01/M00-01/M00-09 coverage: status and evidence per item. M00-09 only claim relevant existing checks available; backend checks not applicable yet, full M00 not accepted.
8. E01 next recommendation: minimal prerequisite, environment/authorization needed, first POC sequence and any evidence that changes the plan. No E01 execution. Rust/SurrealDB/provider feasibility remains unverified.
9. Final todo, actual files modified (expected none tracked), generated artifacts and remaining processes, authority compliance, limitations and reusable lesson only if material. If accidental mutation occurred, report exact effects; do not conceal or revert unapproved user changes.

## 6. Acceptance and stop conditions

E00-AC1 exact target verified without old repo access; AC2 actual Git baseline or absence recorded; AC3 actual frontend/assets/dependency/refinement inventory with evidence and live-vs-fixture distinction; AC4 existing safe checks run or exact justified Not Run; AC5 relevant blueprint/decision gaps and remaining work mapped; AC6 material blockers separated from suggestions; AC7 todo final truthful, initial/final state compared, no unauthorized changes or operations; AC8 next E01 mandate inputs and decision requirements clear. All material unknowns explicitly identified. A test failure may be a valid baseline finding, not E00 failure if observed/reported honestly. Never call a blocked critical prerequisite Pass.

STOP when baseline and evidence sufficient to decide E01, or when blocked by path/authority/security/material missing context. One report only; no second audit to polish wording. Do not implement fixes, create backend, start POC, initialize Git, install runtimes, create DB, deploy, or open new phases. Await explicit next mandate. Aris decides acceptance and E01 authorization. OpenCode must not self-approve.

**End of E00 initial execution mandate.**
