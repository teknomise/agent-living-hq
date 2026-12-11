# Agent HQ — Architecture

Frontend-only React 19 + TypeScript + Vite application. Product: **The Living Engineering Headquarters**; visual identity: **Industrial Intelligence**. All operational data is a cloned seeded `WorkspaceDataset`; request-resolution / review / messaging are in-memory simulations. No backend, persistence, or external integrations.

## Entry points

- `index.html` → `src/main.tsx` → `src/App.tsx`
- `vite.config.ts` — Vite + React + Tailwind; `@` alias; asset-copy plugin; `import.meta.dirname`
- `public/assets/office-floorplan-clean.png`, `public/assets/claude-waiting.png`, `public/assets/aistudio/` — original office + character artwork (unchanged)
- `public/favicon.svg`

## Application composition (`App.tsx`)

- **Workspace state:** `dataset`, `sessionDrafts`, navigation (`topSection`, `workspaceTab`, `selectedRoom`, `activeFloor`, `activeSessionId`, `selectedRequestId`, `scrollTrigger`, `attentionOpen`, `orgTab`), Office layout (`splitView`, `inspectorOpen`, `expandedPopout`, `inspectorTab`), Multi-Agent (`multiAgentLayout`, `multiAgentPanels`, `focusedPanelId`, `multiAgentNavigatorOpen`, `multiAgentInspectorOpen`, `addSessionPickerOpen`, `pendingUnopenedRequest`, `previousMultiAgentLayout`), `inFlightDecisionsRef`.
- **Request actions:** `handlePermissionDecision`, `handleUserInputReply`, `handleResolveBlockedRequest`, `handleWorkReviewDecision`, `handleSendMessage`, `handleSelectAttentionRequest`, `handleSelectWorkItem`, `handleSelectRoomAndSession`, `handleResetLayout`, `handleOpenRequestedSessionInMultiAgent`.
- **Multi-Agent panels:** `handleAddSessionToWorkspace`, `handleClosePanel`, `handleAssignPanelSession`, `handleReorderPanel`, `handleFocusMultiAgentPanel`, `handleToggleFocusPanel`, `handleRemoveSessionFromWorkspace`, `handleChangeMultiAgentLayout`, `getVisiblePanelLimit` (from lib).

## Feature boundaries

### Office mode (`OfficeFloorplan`, `InspectorPanel`, `OfficeControlDock`)

SVG building (`viewBox="10 117 924 537"`, base artwork `office-floorplan-clean.png`, `ROOM_RECTS`, `FLOOR_BANDS`, `ROOM_DEFINITIONS` from `src/data/rooms`, `ORDERED_QUICK_JUMPS`, attention `getAttentionBadgeConfig`, per-room session counts `roomSessionCounts`, hover/selection, attention indicators). Room/floor selection; rendering layers (environment → atmospheric light → room hitboxes → characters → overlays). `getPrimaryUnresolvedForSession` uses shared `getPrimaryAttention` (office status set pending/processing/failed + shared priority). `inspector` reuses shared conversation; `InspectorPanel` tabs conversation/work/files/evidence/session.

### Camera / viewport (`OfficeFloorplan`, `OfficeControlDock`)

- `zoom` 70–160 step 15; `+` / `-` keyboard shortcuts (ignored in text inputs); `onResetView`; container measurement via `ResizeObserver`; `containerWidth`; fit/pan view; `onResetLayout`. Room focus `handleRoomClick`; floor focus. Original camera positions/scales preserved; container-responsive rules.
- **Character (`Claude` waiting-room character in `OfficeFloorplan`, `AgentAvatar` in `SessionNavigator`, research/operations/development rendered agents):** identity vs appearance separated by rendering blocks; `claudePos` (x,y,facingRight,bob,isWalking,dotPhase); `walkTargetRef`; `claudeXRef`; `WAITING_WAYPOINTS`; `requestAnimationFrame` `tick` loop with `dt` clamp; `idleBob` / `walkBob`; `dotPhase`; operational status mapping (`getObservedStatusMeta`, `getStatusPillStyle`, attention); nameplates + attention indicators. Existing rect-based character art + `claude-waiting.png`. `cancelAnimationFrame` on cleanup.

Rendering is not tied to any provider-specific data access; sessions passed as props.

### Conversation (`ConversationTimeline`, `MessageComposer`, `InlineRequestCards`, `RequestStatusIndicator`, `SessionContextContent`)

**Messaging lifecycle.** `addUserMessage` creates `sending`, `markMessageDelivered` transitions matching session + `msgId` only when currently `sending`, `addAgentReply` appends `agent_message` + `timestamp`; IDs are caller-supplied + unique (`crypto.randomUUID()` in `App`); duplicate + unknown no-ops; `MessageDeliveryStatus` remains `sending` / `delivered` / `queued` / `uncertain` / `failed`. `sessionActivityUpdate` shares `lastActivityAt`, `lastActivitySummary`, `lastActivityEventMs`; `eventMs` stale events cannot regress newer activity; session scoping; concurrent + out-of-order safeguards. `lastActivitySummary` precedence between user / agent / pending request is a remaining product ambiguity. `delivered` in this frontend-only app is local/simulated transcript delivery, **not external provider-confirmed delivery**; `queued` / `uncertain` / `failed` are supported rendering states but no new provider transitions are invented.

**Conversation layout** scroll container (inner-container `scrollTo`, no ancestor scrolling); `scrollTrigger` + `highlightedRequestId` effect; `FormattedMessageContent` (inline tokens + fenced code + `renderInlineTokens`); `UserMessageView` (author + timestamp + `DeliveryStatusBadge` + text); `AgentMessageView` (agent name + text + `followUpText` + `ToolActivityPanel`); `ToolActivityPanel` (`renderToolIcon`, expand, per-activity `detail` + `duration`); `SessionContextContent` (`work` / `files` / `evidence` / `session`); `MessageComposer` (per-session `SessionDraftState`, attachment placeholder, Enter-to-send w/ Shift-Enter, read-only historical/disconnected, payload `[Attached: …]`).

**Inline request cards** (`InlinePermissionRequest`, `InlineUserInputRequest`, `InlineBlockedExecution`, `InlineWorkApproval`, `RequestResolutionRecord`): permission (action/environment/reason/impact, approve/reject, retry, processing, error, resolution), user input (question + choices + reply + resolved), execution blocked (description + impact + retry/dismiss + resolution), work approval (acceptance criteria, evidence, test summary, reviewer match, `approvalBlockedReason`, `canApproveWorkItem`, approve/reject/request-changes + note, `onViewEvidence`, `onReviewDecision`, `InlineWorkApproval` reused in Conversation + `SessionContextContent.work`), resolution records. `RequestDecisionActions` shared handler contract. Request status pending labels are type-specific; unresolved = pending/processing/failed/unknown.

### Communication mode (`CommunicationWorkspace`, `SessionNavigator`, `SessionContextInspector`)

Session navigator (search, filters attention/active/history, grouped, per-session unresolved counts, status, room, project, agent, collapse, add/remove when Multi-Agent); session header; observed activity strip; timeline; composer; context inspector tabs; session attention; per-session drafts; session selection preserves unsent drafts per session id.

### Multi-Agent mode (`MultiAgentWorkspace`)

Dual / Quad / Six / Focus grid; per-panel independent conversation + `MessageComposer` + scrolling + drafts + selection + attention; panel reorder / close / focus / assign session / add session; mobile panel switcher; attention strip `getPrimaryAttentionForSession` (→ shared `getPrimaryAttention`, `ATTENTION_TYPE_PRIORITY`, `+N more`, Jump ↓ targets shared inline card `#timeline-req-…` / `#timeline-work-…`); `pendingUnopenedRequest` prompt; `SessionContextInspector`. No duplicated conversation implementation; no per-panel state overwriting.

### Organization (`SecondaryViews` + UnifiedHUD `orgTab`)

Overview (departments, pending attention, observed session bindings, rooms), People (reviewers + formal WorkItem reviewer matching + attention filtering by reviewer/related session + recent reviews), Agents & Sessions (registered agents + runtime bindings + runtime provider + status + room + current activity + linked work + attention), OrgSubTab. Management navigation shared `ManagementMenu`. Organization routes preserved.

### Unified HUD (`UnifiedHUD`, `ManagementMenu`, `AttentionCenterPopover`, `ApprovalsDropdown`, `NeedsYouButton`, `WorkspaceModeSwitcher`, `IndustrialPrimitives`)

One horizontal header row. Left: identity; Office / Communication / Multi-Agent switcher; `ManagementMenu`. Right: LIVE; Needs You (`countUnresolvedRequests`, `AttentionCenterPopover`, pending + history, type meta + impact + resolution); Sessions; Tasks (`findRoomForTask`, `onSelectRoomAndSession`, panel targeting in Multi-Agent); Approvals (`getPendingWorkReviews`, `getReviewedWorkItems`, `canApproveWorkItem`, filters pending/history/approved/changes/rejected, `onSelectWorkItem`); View (`getCurrentViewSummary`, per-mode layout controls incl. Office Full/Split + inspector + popout, Communication Focus/Split/3-Col + toggles, Multi-Agent Dual/Quad/Six/Focus + navigator + inspector + add session); Account; mobile overflow. Escape + outside-click close. **Export transcript** (`downloadSessionTranscript`, `buildSessionTranscript` → JSON download `agent-hq-<agent>-<id8>.json`); **Reset layout**. Popovers rendered inside header; attention closes on selection.

## Pure shared logic (`src/lib`)

- `attention.ts` — `UNRESOLVED_REQUEST_STATUSES`, `ATTENTION_TYPE_PRIORITY`, `isUnresolvedStatus`, `isUnresolvedRequest`, `getUnresolvedRequests`, `getUnresolvedRequestsForSession`, `hasUnresolvedRequestForSession`, `countUnresolvedRequests`, `countPendingWorkReviews`, `getPendingWorkReviews`, `getReviewedWorkItems`, `getPrimaryAttention`.
- `workspace.ts` — `cloneDataset`, `buildInitialPanels`, `getVisiblePanelLimit`, `markRequestProcessing`, `applyPermissionDecision`, `applyUserInputReply`, `applyResolveBlockedRequest`, `applyWorkReviewDecision`, `canApproveWorkItem`, `getWorkReviewBlockReason`, `addUserMessage`, `markMessageDelivered`, `addAgentReply`, `DatasetMutationContext`. Immutable; untouched sessions keep identity; injected `username` / `nowTime` / `nowMs`. Request kinds are validated; session `status` is reconciled with shared `hasUnresolvedRequestForSession`, not independently tracked. Review safeguards (all acceptance verified, no failed tests, evidence present, reviewer match, pending only; `changes_requested` + `rejected` always allowed on pending; approval blocked otherwise) come from shared `canApproveWorkItem`. `work_approval` scroll targets `workItemId`, `execution_blocked` retry/dismiss + session `live`/`needs-you`, blocked-request transcript + resolution wording, user-input `resolved` + session `live`, processing transition + `inFlightDecisionsRef`, `errorMessage` clear. `workingLabel` is cleared when no unresolved request remains.
- `transcript.ts`, `viewSummary.ts`, `rooms.ts`.

## Data model (`src/types/agentHq`)

`WorkspaceDataset`, `AgentSession` + `ConversationTimelineItem` (user_message, agent_message, permission_request, user_input_request, work_approval, blocked_execution, resolution_record; `MessageDeliveryStatus`; `ToolActivity`), `AttentionRequest` + `AttentionRequestType` (permission_required, user_input_required, work_ready_for_review, execution_blocked, execution_failed, delivery_uncertain) + `RequestLifecycleStatus`, `WorkItem` + `AcceptanceCriterion`, `EvidenceRecord`, `TaskItem`, `RoomDefinition`, `RoomId`, `FloorId`, layouts, `SessionDraftState`, `WorkspacePanelSlot`, `AccountIdentity`, `RequestDecisionActions`, `PermissionDecisionKind`, `BlockedResolutionAction`, `WorkItemReviewDecision`. `demoData.DEMO_WORKSPACE_SEED` (cloned; source unmodified at runtime).

## Styling / design tokens

Tailwind CSS v4 + `src/index.css`. `:root` **Industrial Intelligence** variables `--hq-*` (canvas/deep/steel/elevated/gunmetal/muted/platinum/gold-warm/gold-primary + semantic green/violet/cyan/red; fonts Space Grotesk / Plus Jakarta Sans / JetBrains Mono). `@theme inline` maps shared `hq-*` color shortcuts. `.hq-surface-*`, `.hq-popover-enter`, `.hq-ambient-led`, scrollbars, `prefers-reduced-motion`, focus-visible, `hud-label-short` / `hud-label-full`. HUD + dock layout classes. Arbitrary `[#…]` values remain where no shared token exists; `bg-gradient-to-b` etc. match existing generated utilities. `clsx`-style conditional strings inline. No redesign.

## Verification

- `npm run lint`, `npm test` (58 node:test cases), `npm run build`, `npm run preview`
- Browser regression (Playwright): Office/Communication/Multi-Agent/Organization, menus/popovers, request approval/reply/review/blocked retry, multi-agent layouts + panels + drafts + Jump ↓, export, reset, responsive 390/768/1024/1440, console errors; DOM diff + computed-style checks for refactored regions
- **Not available:** pixel-level screenshot diff, no real Claude Code runtime stream, no image viewing in this environment

See `docs/REFACTOR-TODO.md`, `AGENTS.md`, `README.md`.
