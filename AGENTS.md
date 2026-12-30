# AGENTS.md — Agent HQ Engineering Conventions

## Product identity

**Agent HQ — The Living Engineering Headquarters.** Industrial Intelligence command center and spatial office floorplan for monitoring AI coding agents, rooms, tasks, session conversations, attention requests, and formal WorkItem reviews. Frontend-only; seeded in-memory workspace; no backend, no external APIs, no new product features.

**Visual preservation:** preserve the approved Industrial Intelligence appearance, Virtual Office artwork and rendering, Unified HUD (single horizontal row), Adaptive Control Dock (single row), character rendering, navigation, responsive behavior, and interactions. Refactor structure without redesign.

## Workspace boundaries

- Only modify files inside `/Users/aris/Documents/agent-hq-2`. Never touch `agent-hq` (old repo) or unrelated files.
- Local git repo initialized 2026-12-11 (branch `main`, no remote yet). Commit/push only when Aris asks; no deploys or destructive git operations. No credentials or secrets. No unrelated dependency upgrades.
- Preserve existing user changes.

## Architecture conventions

```
src/
├── App.tsx            # composition + workspace state coordination
├── components/        # presentation + interaction components
│   └── ui/            # shared primitives (IndustrialPrimitives)
├── lib/               # pure logic, selectors, transformations (no React/JSX)
│   ├── attention.ts   # attention request selectors
│   ├── dock.ts        # adaptive dock responsive tiers + room label formatting
│   ├── workspace.ts   # pure WorkspaceDataset transformations + panel helpers
│   ├── transcript.ts  # transcript serialization + download
│   ├── viewSummary.ts # layout summary labels
│   └── rooms.ts       # room label → RoomId mapping
├── data/              # static seed data + room definitions
├── types/             # shared type definitions
└── main.tsx
tests/                 # node:test unit + state tests (tsx runner)
docs/                  # architecture + refactoring notes
```

- Prefer extracting meaningful subcomponents and pure functions; avoid arbitrary micro-splitting.
- No new abstractions without demonstrated value. No new state management library. No circular dependencies.
- Keep pure logic (selectors, dataset transformations, formatting) in `src/lib`, unit-test it; keep rendering in components.
- Shared types live in `src/types/agentHq`. Shared handler contracts: `RequestDecisionActions`.

## Component conventions

- Single clear responsibility per component. Composition over god components.
- Reuse shared conversation primitives (`ConversationTimeline`, `MessageComposer`, `InlineRequestCards`, `SessionContextContent`, `SessionContextInspector`) across Office, Communication, Multi-Agent. Do not duplicate per panel.
- Lucide icons only. Match existing class strings, spacing, and tone. Type-only imports where possible.

## State management

- `App` owns: `dataset`, `sessionDrafts`, `activeSessionId`, `selectedRoom`, `activeFloor`, `selectedRequestId`, `scrollTrigger`, `workspaceTab`, `topSection`, `orgTab`, `splitView`, `inspectorOpen`, `inspectorTab`, `expandedPopout`, `multiAgentLayout`, `multiAgentPanels`, `focusedPanelId`, `pendingUnopenedRequest`, `attentionOpen`, `inFlightDecisionsRef`, `commNavigatorOpen`, `multiAgentNavigatorOpen`, `multiAgentInspectorOpen`, `addSessionPickerOpen`, `previousMultiAgentLayout`.
- Dataset mutations are pure `(prev, …ctx) => next` transformations in `src/lib/workspace`; wrap in `setDataset`.
- Per-session drafts keyed by `sessionId`; conversation scrolling and activity expansion are component-local.
- Derive counts (unresolved attention, pending approvals, session occupancy, room counts) from authoritative state; don't synchronize copies.
- No placeholder data invented; no simulated permissions converted to real integrations; keep seeded/demo boundaries honest.

## Styling conventions

- Tailwind CSS v4 + existing CSS variables. Keep Industrial Intelligence palette. Shared `@theme` semantic color shortcuts (`hq-*`) bound to existing `--hq-*` variables; preserve computed values.
- No wholesale CSS migration; no visual redesign; keep arbitrary values when already used. Keep keyboard focus styles + reduced-motion handling.

## Testing requirements

- `npm run lint` (type check) — clean
- `npm test` — unit + state tests for extracted pure logic
- `npm run build` — production build
- Browser regression (Playwright) for critical flows; screenshot + computed-style checks when visual diffing is unavailable
- No test weakening; no regression silently accepted; distinguish pre-existing failures from regressions
- Untested items must be explicitly reported

## Visual preservation checklist

- Office, Unified HUD, Adaptive Control Dock, inspector, Communication, Multi-Agent, Organization, menus/popovers, selections, character rendering, responsive widths (390 / 768 / 1024 / 1440); console error check; layout invariants; DOM diff for refactored regions.

## Todo list discipline

- Maintain a checklist (`docs/REFACTOR-TODO.md`); check items only with evidence; record findings + verification per batch; keep known limitations honest.

## Housekeeping

**Wajib setiap selesai satu tugas** (ketetapan Aris, 24 Des 2026). Tugas belum selesai, dan laporan akhir belum boleh dikirim, sebelum semua ini dijalankan:

1. **Ukur dulu**: catat `df -h /` dan ukuran folder sementara sesi.
2. **Simpan bukti** yang diperlukan ke `docs/verification/`, baru hapus.
3. **Hentikan milik sendiri**: kontainer, server, dan proses latar yang dibuat tugas ini, menurut nama atau ID.
4. **Hapus buatan sendiri**: folder target/build dan salinannya, `work_*`, tembolok cargo/npm khusus uji, salinan biner, database uji, tangkapan layar sementara. Salinan target untuk uji mutasi dihapus segera sesudah uji mutasi selesai, tidak menunggu akhir tugas.
5. **Batas sisa**: paling banyak 500 MB di folder sementara sesi, hanya skrip dan biner yang dipakai tahap berikutnya. Lebih dari itu perlu izin Aris.
6. **Periksa ulang**: tidak ada kontainer atau proses tugas yang tertinggal, `git status` hanya berisi perubahan yang dimaksud, dan ukur disk lagi.
7. **Laporkan**: disk sebelum dan sesudah, yang dihapus, yang sengaja disisakan dan alasannya.

Batasnya:

- Sebelum pekerjaan yang membuat berkas besar (build, uji mutasi, salinan target), sisa disk sistem wajib minimal 10 GB. Kurang dari itu: housekeeping dulu.
- Yang bukan buatan tugas ini (tembolok build Docker bersama, `/tmp` milik projek lain, volume, image) tidak dihapus tanpa izin Aris. Sebut nama dan ukurannya di laporan.
- Lihat isinya sebelum menghapus. Yang sedang dibuka proses lain tidak dihapus.
- `docs/verification/e02-1-r1/closure/` tidak disentuh.

- Remove temporary screenshots, scratch files, generated experiments created by the session; preserve curated verification evidence + docs + source + tests; `docs/verification/refactoring-closure/`.
- Review final diff; check for accidental generated artifacts (`dist`, `node_modules`, `.playwright-mcp`, QA shots).
- Verify no secrets; lockfile integrity; docs match actual implementation.

## Known limitations

- No automated screenshot-pixel diffing; visual verification uses DOM + computed styles + screenshots saved for manual inspection (no image viewing in this environment); see `docs/REFACTOR-TODO.md`.
- No real Claude Code runtime, backend, persistence, or external integrations; workspace data is seeded.
- Model-level conversation screenshots require an image-capable session.
