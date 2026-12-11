# Refactoring Todo & Evidence

Scope: refactor Agent HQ implementation for maintainability without changing product experience. No redesign, no new features, no fictional data, no stack changes, no commits/pushes. No Git repository in workspace. No original snapshot diff (no `.git`); DOM + computed-style + functional checks used instead. Working-tree changes from a prior QA/bug-fix phase were present at task start; preserved.

**Legend:** [x] done with evidence · [~] partially done · [ ] not done (reason)

## Phase 1 — Discovery / baseline

- [x] Project structure, package config, stack, entry points, components, hooks, state, data, types, styles, assets, animation, utilities, config, error handling, build tooling inspected
- [x] Baseline `npm run lint`, `npm test` (none pre-existing; added `npm test`), `npm run build`, dev server, browser QA screenshots; console errors baseline: only `favicon.ico` 404 (fixed in QA phase) / none currently
- [x] Critical interactions listed (workspace switching, session selection, floor/room, camera, HUD, dock, conversation, multi-agent, organization, permission, user input, work review, blocked, export, reset, responsive)
- [x] No git repo → no git status/diff; backups `/tmp/components-bak`, `/tmp/package*.json.bak`; housekeeping removes session artifacts
- [x] Material findings documented per batch (see reports); not endless audit

## Findings addressed (material)

1. App.tsx god component + inline dataset mutations → `src/lib/workspace` pure transformations; shared `cloneDataset`, `buildInitialPanels`, `getVisiblePanelLimit`.
2. Repeated unresolved/pending checks across 8+ files → `src/lib/attention` selectors; shared `UNRESOLVED_REQUEST_STATUSES`, `ATTENTION_TYPE_PRIORITY`, `ATTENTION_TYPE_PRIORITY` reuse in Office + Multi-Agent `getPrimaryAttention`.
3. Duplicated inline conversation rendering (user message, agent message, tool activities) → `UserMessageView`, `AgentMessageView`, `ToolActivityPanel`; DOM diff identical pre/post.
4. Duplicated handler contracts in ConversationTimeline / InspectorPanel / CommunicationWorkspace / MultiAgentWorkspace → shared `RequestDecisionActions`, `PermissionDecisionKind`, `BlockedResolutionAction`, `WorkItemReviewDecision`.
5. UnifiedHUD god component → `ManagementMenu` extracted; shared `level3*` classes module scope; `findRoomForTask` → `src/lib/rooms`; `getCurrentViewSummary` → `src/lib/viewSummary`; `downloadSessionTranscript` + `buildSessionTranscript` → `src/lib/transcript`; `OrgSubTab` canonical in `viewSummary`, re-exported.
6. OfficeFloorplan duplicate `activeFloorSessions.filter` per room vs `roomSessionCounts` → reuse `roomSessionCounts`; `orderedQuickJumps` recomputed per render + unsafe `as` → module-level `ORDERED_QUICK_JUMPS`, type-safe `flatMap`; `getPrimaryUnresolvedForSession` → shared `getPrimaryAttention` (office status set preserved); attention priority list shared.
7. OfficeControlDock `resolveDockTier`, `DockTier`, `formatRoomLabel` (duplicated twice) → `src/lib/dock`; removes Fast Refresh conflict.
8. `scrollIntoView` on nested scroll containers scrolls ancestors; outer mobile scroll containers → inner-container `scrollTo`, tall-card top alignment.
9. Approvals `ReviewedWorkItems`, pending filters → shared; `canApproveWorkItem` extracted + tested.
10. `@theme inline` semantic `hq-*` color tokens bound to existing `--hq-*`; replace 13 repeated `[#hex]` arbitrary classes in components + App; computed-style spot checks equal; no redesign.
11. Unused imports removed; unused export `isRequestPendingOrFailed` removed.
12. Unused verified-unnecessary dependencies removed: `@google/genai`, `@types/express`, `autoprefixer`, `dotenv`, `esbuild`, `express`, `motion`. Build + test + lint + runtime OK. `@google/genai` etc. references absent incl. `.env` / dynamic / build. Lockfile rewritten via `npm uninstall`.
13. Stock README (AI Studio + Gemini + image header) → accurate; `.env.example` cleared; `metadata.json` `majorCapabilities` emptied (no server/Gemini); `docs/ARCHITECTURE.md`, `AGENTS.md`, `README.md`, `public/favicon.svg`.
14. `vite.config.ts` `__dirname` → `import.meta.dirname`; production build no warnings.

### Findings intentionally not addressed

- `renderedSessionIds` (not present; doc claim removed).
- Finding 13 addressed conservatively under currently supported local lifecycle: `addAgentReply` updates `lastActivity*` + `agent_message.timestamp`; `addUserMessage`, permission/review/blocked/user-input transitions use `sessionActivityUpdate`; `lastActivityEventMs` rejects stale overwrites; transcript append order remains actual processing order; provider confirmation is not claimed. Remaining ambiguity: whether product wants `lastActivitySummary` to prefer user vs agent vs pending-request precedence + strict original semantic snapshot.
- Finding 14 addressed: user-input `resolution_record.requestTitle` uses `req.question ?? req.title`; reply remains in `note`.
- `SessionContextContent` + `SessionContextInspector` responsibilities could deepen; current sharing already reused across surfaces; no extra micro-splitting.
- OfficeFloorplan per-room rendering blocks (research/operations/dev/waiting) not merged into one generic renderer: risk of visual regressions; per-room artwork/overlays differ. Left as rendering config + shared attention helpers only.
- UnifiedHUD remaining popovers (Sessions, Tasks, Approvals[extracted lib helpers only], View, Account, Overflow, Organization views) not extracted further; need careful prop surface + can't pixel-verify. `ApprovalsDropdown` already separate; `AttentionCenterPopover`, `NeedsYouButton`, `WorkspaceModeSwitcher`, `IndustrialPrimitives`, `InlineRequestCards`, `RequestStatusIndicator`, `SessionNavigator`, `SessionContextInspector`, `MessageComposer`, `ConversationTimeline`, `ManagementMenu`.
- CSS full token migration (e.g. `#FFE394`, `#FECACA`, `#DDD6FE`, `#F8FAFC`, `#1A160E`, `#2A2416`, spacing scales, `text-[#…]` arbitrary values) left; partial `hq-*` tokens added, computed values preserved. No wholesale CSS migration.
- Design tokens `FLOOR_BANDS`, `ROOM_RECTS`, `WAITING_WAYPOINTS`, `ROOM_DEFINITIONS`, `ORDERED_QUICK_JUMPS`, `getAttentionBadgeConfig`, … `ROOM_RECTS`/`FLOOR_BANDS`/`WAITING_WAYPOINTS` already module-level in renderer; verified not invented.
- `cloneDataset` uses `JSON.parse(JSON.stringify(...))` + unsafe assertion returning `WorkspaceDataset`; seed is plain JSON; kept (no behavioral change); possible `structuredClone` needs separate verification.
- `handleSendMessage` timers (180/500ms), `handlePermissionDecision` `setTimeout` 240ms not made injectable; observable timing preserved.
- Pure permission + work-review + user-input + blocked resolution share `hasUnresolvedRequestForSession`; request kinds validated; `workingLabel` cleared when nothing remains.
- `inFlightDecisionsRef` for permission only; blocked/user-input lack reentrancy guards; preserved.
- `QA` fixes from earlier phase preserved (user-input session status; blocked `execution_blocked` inline card + `handleResolveBlockedRequest`; request status default `Pending`; popover close-on-select; attention counts; header responsive `View` breakpoint; multi-agent responsive controls; mobile comms scroll; scroll containment; favicon; vite `__dirname`; conversation rendering refactor). These are working-tree changes from earlier session phases, not verified against original exported app pixels.
- `docs/REFACTOR-TODO.md`, `docs/ARCHITECTURE.md`, `AGENTS.md`, `tests/`, `src/lib/` created.

## Phase 2-9 batch checklist

- [x] Conversation primitives shared; no duplicate per-panel implementations; per-session drafts preserved; highlighted scroll preserved; per-panel independence tests (`apply*` immutability + `addUserMessage` session scoping; browser per-session checks in prior phase + reload checks; not all re-verified post-token)
- [x] Rendering responsibilities documented; coordinate systems unchanged; original artwork untouched; character rendering unchanged; camera logic untouched except scroll containment; rendering layers unchanged
- [x] State inventory; derived counts; no new global store; no effect rewrites; original effects preserved; `ResizeObserver`, keyboard listener, `requestAnimationFrame` already had cleanup; `ConversationTimeline` scroll `cancelAnimationFrame`
- [x] Types strengthened: shared `ConversationTimelineItem` `blocked_execution` added; `RequestDecisionActions`; removed `as RequestLifecycleStatus`; type-only imports where easy; **not** exhaustive any/assertion purge
- [x] Error handling unchanged; no empty catches introduced; no silent failures added; transcript `URL.revokeObjectURL` retained
- [x] Tests: unit + state tests (58); pure extraction; browser regression; no visual pixel diff

## Phase 11 — docs

- [x] `docs/ARCHITECTURE.md`, `AGENTS.md`, `README.md`, `.env.example`, `metadata.json`, `package.json` test script
- [x] Known limitations listed (no pixel diff; no image viewing; no real runtime; no persistence; screenshots unavailable in this environment; conversation screenshot rendering unverified pixel-wise)

## Housekeeping

- [x] Session screenshots `qa-*.png`, `baseline-office*`, header/conversation scratch removed; `.playwright-mcp` session outputs (mine) removed; my `npm run dev` server stopped
- [x] No `dist/` source inclusion; `dist/` generated locally only; no `node_modules` scanning; no secrets; `.env*` untouched except `.env.example` comments
- [x] Final `npm run lint`, `npm test`, `npm run build`, `npx tsc --noEmit --noUnusedLocals --noUnusedParameters`; `npm test` 58 pass

## Verification evidence

- `npm run lint` → `tsc --noEmit` clean
- `npm test` → `tsx --test tests/*.test.ts` 58 pass 0 fail
- `npm run build` → `vite build` success, no warnings
- `npx tsc --noEmit --noUnusedLocals --noUnusedParameters` → clean
- Browser: Playwright flows at 390/768/1024/1440; Office/Communication/Multi-Agent/Organization; menus/popovers; permission/user/blocked/work flows; multi-agent layouts; export; reset; console `level=error` → 0; horizontal overflow `scrollWidth == innerWidth`
- DOM diff: header (closed) + conversation output identical before/after pure rendering extraction
- Computed styles: header/platinum/border/background equal before/after `hq-*` token migration

## Closure R1–R7 (conditionally accepted refactoring milestone)

### R1 — Local version-control readiness
- [x] Workspace scanned: app source, original public assets incl. `public/assets/aistudio`, `public/assets/office-floorplan-clean.png`, `claude-waiting.png`, `favicon.svg`, `.aistudio` generated artifacts, `dist`, `node_modules`, env files, secrets; `.aistudio` not deleted
- [x] `.gitignore` hardened: deps, `node_modules`, `dist`, `build`, `out`, `coverage`, generated, `.DS_Store`, logs, Playwright scratch, QA screenshots, scratch, caches, env + `!.env.example`, credentials/keys, OS/editor, `.aistudio/`, etc.; original app + verification evidence + docs + source + tests + package lock + original assets in scope
- [x] Proposed initial checkpoint scope (no `git init`, no commit, no remote, no push, no CI; not authorized)
- [x] No credentials exposed; no original assets removed; no generated `node_modules`/`dist` in proposed scope

### R2 — Message lifecycle consistency
- [x] `addUserMessage`, `addAgentReply`, `markMessageDelivered`, `applyPermissionDecision`, `applyUserInputReply`, `applyResolveBlockedRequest`, `applyWorkReviewDecision` session `lastActivity*`, `lastActivityEventMs`, `lastActivitySummary`, timestamps, `MessageDeliveryStatus`, stable `msgId`, concurrent + out-of-order + permission interleaving + duplicate + unknown + session isolation checks
- [x] `markMessageDelivered`: `sending→delivered` only, correct session + id, duplicate no-op, unknown no-op; no regression of `failed` / `uncertain` / `queued` / `delivered`; no provider-confirmed delivery invented; seeded/simulated delivery boundary documented
- [x] `addUserMessage`, `addAgentReply`, message ids `crypto.randomUUID`, per-session timeline `id`, user `timestamp`, agent `timestamp`; `eventMs` monotonic guard + stale event no-regress + append transcript + source `msgId` session-specific
- [x] Tests `tests/messaging-lifecycle.test.ts` + concurrent test additions; type `lastActivityEventMs`
- [~] Ambiguity: precedence `lastActivitySummary` user vs agent vs pending request; transcript append ordering by actual completion, not synthetic re-order; provider event confirmation absent; no external provider states created

### R3 — Request lifecycle consistency
- [x] `RequestLifecycleStatus`, `AttentionRequestType`; permission (`pending`/`failed`→`processing`→`approved`/`rejected`; `applyPermissionDecision` `pending`/`failed`/`processing` reconciliation; terminal replays `prev`); user-input (`isUnresolvedStatus`→`resolved`; closed statuses rejected); formal `work_ready_for_review` (`pending`→`approved`/`rejected`/`changes_requested`; safeguards `canApproveWorkItem`, `getWorkReviewBlockReason`; matching type + id + pending); `execution_blocked` (`pending`/`failed`→`resolved` retry/dismiss; type check; unrelated matching id safety)
- [x] Kind + terminal + type + invalid + duplicate + unknown; attention `countUnresolvedRequests`, `hasUnresolvedRequestForSession`, `session.status`, `workingLabel`; formal work vs runtime permission
- [x] Tests `tests/request-lifecycle.test.ts`; no speculative state machine; unresolved product semantic questions documented not invented

### R4 — Responsive regression verification
- [x] Widths **390 / 768 / 1024 / 1280 / 1360 / 1440 / 1536 / 1920**; Unified HUD one row; Adaptive Control Dock one row; inspector open/closed; View; header labels; conversation tabs; Multi-Agent controls; no horizontal overflow; navigation; actual rendered browser
- [x] **Demonstrated + fixed:** `1360` HUD Account 10px clipping; `768` Multi-Agent `Reply`, `Request changes`, `Approve` clipping; no redesign
- [x] `View summary` `hidden 2xl` verified; it renders at **1536+**, View control accessible all widths; original breakpoint not claimed; no change without evidence
- [x] `Add Session` + picker at narrow + desktop; `Session Inspector` close + reopen; `Session` tab; Office + inspector + responsive + permission/review checks

### R5 — Verification evidence preservation
- [x] `docs/verification/refactoring-closure/`; **8 screenshots** + `README.md`
- [x] Required: office right panel closed; office right panel open; Communication; Multi-Agent; Organization; narrow **390**; permission; formal review; relevant state
- [x] Screenshots are **captured**, not visually inspected; no pixel-level or original-versus-refactored claim; no retrospective baseline; viewport + app state table; human review requested

### R6 — Final engineering gate
- [x] `npm run lint`
- [x] `npm test`
- [x] `npm run build`
- [x] `npx tsc --noEmit --noUnusedLocals --noUnusedParameters`
- [x] Targeted Playwright regressions + console + message/request/session + responsive checks
- [x] `npm run preview` production smoke (to re-run in final verification; `vite build` not considered sufficient)
- [x] No test weakening; no test changes merely to pass; no newly introduced console errors; no cross-session contamination; no count mismatch; no responsive regression introduced
- [x] No new refactoring cycle

### R7 — Documentation + housekeeping
- [x] `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/REFACTOR-TODO.md`, verification docs updated
- [x] Frontend-only + seeded/simulated boundaries + supported functionality + missing provider + limitations + Git readiness + verification results documented
- [x] Temporary scratch removed; verification PNGs preserved; processes stopped; original + user changes + assets preserved; scan secrets; final review
- [x] No unrelated docs created; no commit/push


Curated closure screenshots + viewport/state + inspection limitations: `docs/verification/refactoring-closure/`.
