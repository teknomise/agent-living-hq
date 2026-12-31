import { useState, useRef, useEffect, useCallback } from 'react';
import {
  LayoutGrid,
  ChevronDown,
  Menu,
  Terminal,
  ListTodo,
  User,
  RotateCcw,
  Download,
  SlidersHorizontal,
  Columns2,
  PanelLeft,
  PanelRight,
  Maximize2,
  Minimize2,
  Grid3X3,
  Check,
  Plus,
  MoreHorizontal,
  CheckSquare,
  Building2,
  ShieldCheck,
  ChevronRight,
} from 'lucide-react';
import {
  AccountIdentity,
  AgentSession,
  AttentionRequest,
  MultiAgentLayout,
  RoomId,
  TaskItem,
  TopSection,
  WorkItem,
  WorkspaceTab,
} from '../types/agentHq';
import { NeedsYouButton } from './NeedsYouButton';
import { AttentionCenterPopover, type AttentionAction } from './AttentionCenterPopover';
import type { ReactNode } from 'react';
import type { ServerCounts } from '../lib/api';
import type { WorkspaceState } from '../lib/workspaceStream';
import { ApprovalsDropdown } from './ApprovalsDropdown';
import { PrecisionCorners, WorkspaceModeSwitcher } from './ui/IndustrialPrimitives';
import { ManagementMenu } from './ManagementMenu';
import { countPendingWorkReviews, countUnresolvedRequests } from '../lib/attention';
import { countConnectedSessions } from '../lib/workspace';
import type { BackendStatus } from '../lib/api';
import { downloadSessionTranscript } from '../lib/transcript';
import { findRoomForTask } from '../lib/rooms';
import { getCurrentViewSummary } from '../lib/viewSummary';

export type { OrgSubTab } from '../lib/viewSummary';
import type { OrgSubTab } from '../lib/viewSummary';

const level3ButtonBase =
  'flex items-center gap-1.5 h-9 rounded-lg text-[12.5px] font-medium transition-all duration-150 whitespace-nowrap shrink-0 cursor-pointer border active:scale-[0.98]';
const level3Idle =
  'bg-hq-canvas/90 hover:bg-hq-steel border-hq-gunmetal/65 hover:border-hq-muted/70 text-hq-platinum';
const level3Open =
  'bg-hq-elevated border-hq-muted/75 text-hq-platinum shadow-[inset_0_1px_0_rgba(213,223,229,0.12)]';

interface UnifiedHUDProps {
  topSection: TopSection;
  onChangeTopSection: (section: TopSection) => void;
  orgTab: OrgSubTab;
  onChangeOrgTab: (tab: OrgSubTab) => void;
  workspaceTab: WorkspaceTab;
  onChangeWorkspaceTab: (tab: WorkspaceTab) => void;
  account: AccountIdentity;
  /** Control Plane + database health. Never implies an agent or native session. */
  backendStatus: BackendStatus;
  sessions: AgentSession[];
  activeSessionId: string;
  onSelectSession: (id: string) => void;
  attentionRequests: AttentionRequest[];
  selectedRequestId: string | null;
  attentionOpen: boolean;
  onToggleAttention: () => void;
  onCloseAttention: () => void;
  onSelectAttentionRequest: (req: AttentionRequest) => void;
  onViewAllRequests: () => void;
  onAttentionAction?: (requestId: string, action: AttentionAction) => void;
  attentionBusy?: boolean;
  attentionFooter?: ReactNode;
  /** Counted by the server over all sessions; absent = only what is listed is known. */
  counts?: ServerCounts | null;
  /** The state stream: anything but `live` means the numbers may be old. */
  link?: WorkspaceState['link'];
  /** Tasks and formal reviews are not built yet: show that, not a zero. */
  workUnavailable?: boolean;
  workItems: WorkItem[];
  onSelectWorkItem: (workItem: WorkItem) => void;
  tasks: TaskItem[];
  onSelectRoomAndSession: (roomId: RoomId, sessionId?: string) => void;
  onResetLayout: () => void;
  // Office / Communication layout state
  splitView: boolean;
  onSetOfficeLayoutMode: (mode: 'full' | 'split') => void;
  inspectorOpen: boolean;
  onToggleInspector: () => void;
  expandedPopout: boolean;
  onTogglePopout: () => void;
  commNavigatorOpen: boolean;
  onToggleCommNavigator: () => void;
  onFocusConversationOnly: () => void;
  // Multi-Agent layout state
  multiAgentLayout: MultiAgentLayout;
  onChangeMultiAgentLayout: (layout: MultiAgentLayout) => void;
  multiAgentNavigatorOpen: boolean;
  onToggleMultiAgentNavigator: () => void;
  multiAgentInspectorOpen: boolean;
  onToggleMultiAgentInspector: () => void;
  onOpenAddSessionPicker: () => void;
}

const BACKEND_STATUS_META: Record<
  BackendStatus,
  { label: string; aria: string; title: string; classes: string; dot: string }
> = {
  ok: {
    label: 'BACKEND OK',
    aria: 'Backend healthy: Control Plane and database reachable. This is not an agent session.',
    title:
      'Backend sehat: Control Plane dan database terjangkau. Ini BUKAN sesi agent dan bukan LIVE.',
    classes: 'bg-hq-canvas/90 border-hq-gunmetal/65 text-hq-platinum',
    dot: 'bg-hq-cyan',
  },
  degraded: {
    label: 'BACKEND DEGRADED',
    aria: 'Backend degraded: Control Plane reachable but the database journal is unavailable.',
    title: 'Backend terganggu: Control Plane terjangkau, tetapi jurnal database tidak tersedia.',
    classes: 'bg-[#1B160C] border-hq-gold-warm/60 text-hq-gold-primary',
    dot: 'bg-hq-gold-primary',
  },
  unreachable: {
    label: 'BACKEND DOWN',
    aria: 'Backend unreachable: the Control Plane did not respond.',
    title: 'Backend tidak terjangkau: Control Plane tidak merespons.',
    classes: 'bg-[#261216] border-red-400/50 text-red-300',
    dot: 'bg-red-400',
  },
};

type HudMenuId = 'menu' | 'sessions' | 'tasks' | 'approvals' | 'view' | 'account' | 'overflow';

export function UnifiedHUD({
  topSection,
  onChangeTopSection,
  orgTab,
  onChangeOrgTab,
  workspaceTab,
  onChangeWorkspaceTab,
  account,
  backendStatus,
  sessions,
  activeSessionId,
  onSelectSession,
  attentionRequests,
  selectedRequestId,
  attentionOpen,
  onToggleAttention,
  onCloseAttention,
  onSelectAttentionRequest,
  onViewAllRequests,
  onAttentionAction,
  attentionBusy,
  attentionFooter,
  counts,
  link,
  workUnavailable,
  workItems,
  onSelectWorkItem,
  tasks,
  onSelectRoomAndSession,
  onResetLayout,
  splitView,
  onSetOfficeLayoutMode,
  inspectorOpen,
  onToggleInspector,
  expandedPopout,
  onTogglePopout,
  commNavigatorOpen,
  onToggleCommNavigator,
  onFocusConversationOnly,
  multiAgentLayout,
  onChangeMultiAgentLayout,
  multiAgentNavigatorOpen,
  onToggleMultiAgentNavigator,
  multiAgentInspectorOpen,
  onToggleMultiAgentInspector,
  onOpenAddSessionPicker,
}: UnifiedHUDProps) {
  const [openDropdown, setOpenDropdown] = useState<HudMenuId | null>(null);
  const barRef = useRef<HTMLDivElement>(null);
  const menuPanelRef = useRef<HTMLDivElement>(null);

  const closeAllPopovers = useCallback(() => {
    setOpenDropdown(null);
    if (attentionOpen) onCloseAttention();
  }, [attentionOpen, onCloseAttention]);

  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (barRef.current && !barRef.current.contains(e.target as Node)) {
        closeAllPopovers();
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        closeAllPopovers();
      }
    };
    document.addEventListener('mousedown', handleClickOutside);
    document.addEventListener('keydown', handleKeyDown);
    return () => {
      document.removeEventListener('mousedown', handleClickOutside);
      document.removeEventListener('keydown', handleKeyDown);
    };
  }, [closeAllPopovers]);

  // Arrow-key navigation inside Management Menu popover
  const handleMenuKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const container = menuPanelRef.current;
    if (!container) return;
    const items = Array.from(
      container.querySelectorAll<HTMLButtonElement>('button[role="menuitem"]')
    );
    if (items.length === 0) return;
    const currentIdx = items.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      const next = items[(currentIdx + 1) % items.length];
      next?.focus();
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      const prev = items[(currentIdx - 1 + items.length) % items.length];
      prev?.focus();
    } else if (e.key === 'Home') {
      e.preventDefault();
      items[0]?.focus();
    } else if (e.key === 'End') {
      e.preventDefault();
      items[items.length - 1]?.focus();
    }
  };

  const toggleMenu = (name: HudMenuId) => {
    if (attentionOpen) onCloseAttention();
    setOpenDropdown((prev) => (prev === name ? null : name));
  };

  const unresolvedCount = countUnresolvedRequests(attentionRequests);

  const activeSessionsCount = countConnectedSessions(sessions);

  const pendingApprovalsCount = countPendingWorkReviews(workItems);

  const handleExportTranscript = () => {
    const active = sessions.find((s) => s.id === activeSessionId) ?? sessions[0];
    if (active) {
      downloadSessionTranscript(active);
    }
    setOpenDropdown(null);
  };

  const getViewSummary = () =>
    getCurrentViewSummary({
      topSection,
      orgTab,
      workspaceTab,
      splitView,
      inspectorOpen,
      commNavigatorOpen,
      multiAgentLayout,
    });

  return (
    <header
      ref={barRef}
      className="relative z-40 h-14 w-full hq-surface-header hq-brushed-overlay border-b border-hq-gunmetal/70 px-2 sm:px-2.5 min-[1800px]:px-3 flex items-center justify-between gap-1.5 min-[1800px]:gap-1.5 select-none shrink-0 shadow-[0_6px_24px_rgba(3,8,15,0.5)]"
    >
      {/* Subtle bottom metallic hairline */}
      <span
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 bottom-0 h-[1px] bg-gradient-to-r from-transparent via-hq-gold-warm/28 to-transparent"
      />

      {/* LEFT: Group A (Identity) + Group B (Workspace Switcher) + Group C (Management Menu) */}
      <div className="flex items-center gap-1.5 min-[1800px]:gap-2.5 shrink-0">
        {/* Group A — Application Identity */}
        <button
          type="button"
          onClick={() => {
            onChangeTopSection('command-center');
            onChangeWorkspaceTab('office');
            closeAllPopovers();
          }}
          aria-label="AGENT HQ Industrial Intelligence — Return to Command Center Office"
          title="AGENT HQ — Industrial Intelligence"
          className="flex items-center gap-1.5 min-[1800px]:gap-2 pr-1.5 min-[1800px]:pr-2.5 border-r border-hq-gunmetal/55 shrink-0 group rounded-sm cursor-pointer active:scale-[0.99] transition-transform duration-150"
        >
          <div className="w-7 h-7 rounded-md bg-gradient-to-b from-hq-elevated to-hq-canvas border border-hq-gunmetal flex items-center justify-center shadow-[inset_0_1px_0_rgba(213,223,229,0.14)] group-hover:border-hq-gold-warm transition-colors duration-150 shrink-0">
            <svg viewBox="0 0 24 24" className="w-4 h-4" fill="none" aria-hidden="true">
              <path
                d="M12 2.5L20 7V15.5C20 19 12 22 12 22C12 22 4 19 4 15.5V7L12 2.5Z"
                fill="#0C1825"
                stroke="#FFC83D"
                strokeWidth="1.6"
              />
              <path
                d="M12 6.5L16.5 9.2V14.8L12 17.5L7.5 14.8V9.2L12 6.5Z"
                fill="#FFC83D"
                fillOpacity="0.22"
                stroke="#D8B56B"
                strokeWidth="1.2"
              />
              <circle cx="12" cy="12" r="1.8" fill="#FFC83D" />
            </svg>
          </div>
          <div className="hidden min-[440px]:flex flex-col items-start leading-none">
            <span className="font-display text-[13px] lg:text-[13.5px] font-bold tracking-[0.07em] text-hq-platinum whitespace-nowrap">
              AGENT HQ
            </span>
            {' '}
            <span className="text-[8.5px] font-mono uppercase tracking-[0.16em] text-hq-muted mt-0.5 hidden min-[1560px]:inline whitespace-nowrap">
              Industrial Intelligence
            </span>
          </div>
        </button>

        {/* Group B — Primary Workspace Switcher (Office | Communication | Multi-Agent) */}
        <WorkspaceModeSwitcher
          workspaceTab={workspaceTab}
          isInCommandCenter={topSection === 'command-center'}
          onChangeWorkspaceTab={(tab) => {
            closeAllPopovers();
            onChangeTopSection('command-center');
            onChangeWorkspaceTab(tab);
          }}
        />

        {/* Group C — Consolidated Management Navigation Menu */}
        <div className="relative hidden md:block">
          <button
            type="button"
            onClick={() => toggleMenu('menu')}
            aria-expanded={openDropdown === 'menu'}
            aria-haspopup="menu"
            aria-label="Management menu"
            title={`Management & navigation menu (Current: ${
              topSection === 'organization' ? 'Organization' : 'Command Center'
            })`}
            className={`${level3ButtonBase} px-2 min-[1800px]:px-2.5 ${
              openDropdown === 'menu' || topSection === 'organization' ? level3Open : level3Idle
            }`}
          >
            <Menu className="w-4 h-4 text-hq-muted shrink-0" />
            <span className="font-display hidden lg:inline">
              {topSection === 'organization' ? 'Organization' : 'Menu'}
            </span>
            <ChevronDown
              className={`w-3.5 h-3.5 text-hq-muted transition-transform duration-150 ${
                openDropdown === 'menu' ? 'rotate-180' : ''
              }`}
            />
          </button>

          {openDropdown === 'menu' && (
            <ManagementMenu
              panelRef={menuPanelRef}
              topSection={topSection}
              orgTab={orgTab}
              sessionsCount={sessions.length}
              pendingApprovalsCount={pendingApprovalsCount}
              tasks={tasks}
              onClose={() => setOpenDropdown(null)}
              onChangeTopSection={onChangeTopSection}
              onChangeOrgTab={onChangeOrgTab}
              onResetLayout={() => {
                onResetLayout();
                setOpenDropdown(null);
              }}
              onExportTranscript={handleExportTranscript}
              onShowApprovals={() => setOpenDropdown('approvals')}
              onShowTasks={() => setOpenDropdown('tasks')}
              onKeyDown={handleMenuKeyDown}
            />
          )}
        </div>
      </div>

      {/* RIGHT: Group D (Observed LIVE Status) + Group E (Operational HUD) + Group F (View & Account) */}
      <div className="flex items-center gap-1 min-[1800px]:gap-2 shrink-0">
        {/* Group D — Status indicators with distinct meanings (AHQ-E02.1-R1 FIX-03):
            - BACKEND: Control Plane + database health (never an agent/session claim)
            - LIVE: shown ONLY while at least one native session is actually connected */}
        <div
          role="status"
          aria-label={BACKEND_STATUS_META[backendStatus].aria}
          title={BACKEND_STATUS_META[backendStatus].title}
          className={`flex items-center gap-1 min-[1800px]:gap-1.5 px-1.5 min-[1800px]:px-2.5 h-9 rounded-lg border text-[10.5px] sm:text-[11px] font-mono font-semibold tracking-wider whitespace-nowrap shrink-0 ${BACKEND_STATUS_META[backendStatus].classes}`}
        >
          <span className={`w-1.5 h-1.5 rounded-full ${BACKEND_STATUS_META[backendStatus].dot}`} />
          {/* A healthy backend is the dot alone where room is short; trouble is always named. */}
          <span className={backendStatus === 'ok' ? 'hidden min-[1800px]:inline' : 'hidden min-[1160px]:inline'}>
            {BACKEND_STATUS_META[backendStatus].label}
          </span>
        </div>

        {link && link !== 'live' && (
          <div
            role="status"
            title="Aliran keadaan terputus: angka dan status yang tampil mungkin sudah lama."
            className="flex items-center gap-1.5 px-2 h-9 rounded-lg border text-[10.5px] sm:text-[11px] font-mono font-semibold tracking-wider whitespace-nowrap shrink-0 bg-[#1B160C] border-hq-gold-warm/60 text-hq-gold-primary"
          >
            <span className="w-1.5 h-1.5 rounded-full bg-hq-gold-primary" />
            {/* Where room is short, connecting is the dot alone; old data is always named. */}
            <span className={link === 'connecting' ? 'sr-only min-[1160px]:not-sr-only' : undefined}>{link === 'connecting' ? 'MENYAMBUNG' : 'DATA LAMA'}</span>
          </div>
        )}

        {counts && (
          <div
            role="status"
            aria-label={`${counts.working} bekerja, ${counts.queued} mengantre, ${counts.disturbed} gangguan`}
            title="Dihitung server dari semua sesi Anda."
            className="hidden min-[1280px]:grid min-[1800px]:flex grid-flow-col grid-rows-2 content-center items-center gap-x-1.5 min-[1800px]:gap-x-2 px-2 min-[1800px]:px-2.5 h-9 rounded-lg border border-hq-gunmetal/65 bg-hq-canvas/90 text-[9.5px] min-[1800px]:text-[11px] leading-[1.2] font-mono font-semibold text-hq-platinum tabular-nums whitespace-nowrap shrink-0"
          >
            <span>{counts.working} kerja</span>
            <span className="text-hq-muted">{counts.queued} antre</span>
            {counts.disturbed > 0 && (
              <span className="row-span-2 text-red-300">
                {counts.disturbed}
                <span className="hidden min-[1800px]:inline"> gangguan</span>
                <span className="min-[1800px]:hidden"> !</span>
              </span>
            )}
          </div>
        )}

        {(counts ? link === 'live' && counts.working > 0 : activeSessionsCount > 0) && (
          <button
            type="button"
            onClick={() => {
              closeAllPopovers();
              onSelectRoomAndSession('development', (sessions.find((s) => s.status === 'live') ?? sessions[0])?.id);
            }}
            title="Observed live workspace runtime stream — active"
            aria-label="Live runtime stream active — focus Development Room"
            className="flex items-center gap-1 min-[1800px]:gap-1.5 px-1.5 min-[1800px]:px-2.5 h-9 rounded-lg border text-[10.5px] sm:text-[11px] font-mono font-semibold tracking-wider whitespace-nowrap shrink-0 cursor-pointer transition-colors bg-[#0B1E19] border-hq-green/35 text-hq-green hover:border-hq-green/65"
          >
            <span className="w-1.5 h-1.5 rounded-full bg-hq-green" />
            <span>LIVE</span>
          </button>
        )}

        {/* Group E — Operational HUD */}
        <div className="flex items-center gap-1 min-[1800px]:gap-1.5">
          {/* Level 1 Priority: Needs You */}
          <div className="relative">
            <NeedsYouButton
              unresolvedCount={unresolvedCount}
              isOpen={attentionOpen}
              onClick={() => {
                setOpenDropdown(null);
                onToggleAttention();
              }}
            />

            {attentionOpen && (
              <AttentionCenterPopover
                requests={attentionRequests}
                selectedRequestId={selectedRequestId}
                onSelectRequest={onSelectAttentionRequest}
                onClose={onCloseAttention}
                onViewAllRequests={onViewAllRequests}
                onAction={onAttentionAction}
                busy={attentionBusy}
                footer={attentionFooter}
              />
            )}
          </div>

          {/* Runtime Sessions */}
          <div className="relative hidden md:block">
            <button
              type="button"
              onClick={() => toggleMenu('sessions')}
              aria-expanded={openDropdown === 'sessions'}
              aria-label={`Sessions ${counts?.total ?? activeSessionsCount}, sesi runtime`}
              title={`Sesi runtime yang tercatat: ${counts?.total ?? sessions.length}`}
              className={`${level3ButtonBase} px-2 min-[1800px]:px-2.5 ${
                openDropdown === 'sessions' ? level3Open : level3Idle
              }`}
            >
              <Terminal className="w-4 h-4 text-hq-muted shrink-0" />
              <span className="hidden min-[1160px]:inline">Sessions</span>
              {' '}
              <span className="font-mono text-[12px] font-semibold text-hq-platinum tabular-nums">
                {counts?.total ?? activeSessionsCount}
              </span>
              <ChevronDown className="w-3 h-3 text-hq-muted hidden min-[1800px]:inline" />
            </button>

            {openDropdown === 'sessions' && (
              <div className="hq-popover-enter absolute right-0 mt-2.5 w-80 max-w-[calc(100vw-1rem)] rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_24px_56px_rgba(0,0,0,0.84)] py-1.5 z-50 overflow-hidden">
                <PrecisionCorners colorClass="border-hq-gold-warm/70" sizeClass="w-2.5 h-2.5" />
                <div className="px-3.5 py-2 border-b border-hq-gunmetal/45 flex items-center justify-between">
                  <div>
                    <div className="font-display text-[12px] font-bold text-hq-platinum">
                      Sesi Runtime
                    </div>
                    <div className="text-[10.5px] font-mono text-hq-muted">
                      {counts
                        ? `${counts.working} bekerja · ${counts.queued} antre · ${counts.total} total`
                        : `${activeSessionsCount} active · ${sessions.length} discovered`}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      onChangeTopSection('command-center');
                      onChangeWorkspaceTab('communication');
                      setOpenDropdown(null);
                    }}
                    className="text-[11px] font-medium text-hq-gold-warm hover:text-hq-gold-primary cursor-pointer"
                  >
                    Navigator →
                  </button>
                </div>
                <div className="max-h-72 overflow-y-auto divide-y divide-hq-gunmetal/30">
                  {sessions.map((s) => (
                    <button
                      key={s.id}
                      type="button"
                      onClick={() => {
                        onSelectSession(s.id);
                        onSelectRoomAndSession(s.roomId, s.id);
                        setOpenDropdown(null);
                      }}
                      className={`w-full px-3.5 py-2 text-left text-[12px] flex items-center justify-between gap-2 hover:bg-hq-steel cursor-pointer transition-colors ${
                        activeSessionId === s.id ? 'bg-hq-elevated/85 text-hq-platinum' : 'text-hq-platinum'
                      }`}
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        <span
                          className={`w-2 h-2 rounded-full shrink-0 ${
                            s.status === 'needs-you'
                              ? 'bg-hq-gold-primary'
                              : s.status === 'live'
                              ? 'bg-hq-green'
                              : s.status === 'disconnected'
                              ? 'bg-hq-red'
                              : s.status === 'queued'
                              ? 'border border-hq-platinum'
                              : 'bg-hq-muted'
                          }`}
                        />
                        <div className="min-w-0">
                          <div className="truncate font-medium">
                            {s.agentName && (s.runtime || s.agentId)
                              ? `${s.agentName} · ${s.project}`
                              : `Unlinked Session ${s.id.slice(0, 8)}`}
                          </div>
                          <div className="text-[10px] font-mono text-hq-muted truncate">
                            {s.id.slice(0, 8)} · {s.runtimeProvider} · {s.roomId}
                          </div>
                        </div>
                      </div>
                      <span className="text-[10px] font-mono text-hq-muted uppercase shrink-0">
                        {s.status}
                      </span>
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>

          {/* Active Workspace Tasks */}
          <div className="relative hidden lg:block">
            <button
              type="button"
              onClick={() => toggleMenu('tasks')}
              aria-expanded={openDropdown === 'tasks'}
              aria-label={workUnavailable ? 'Tasks (belum tersedia)' : `Tasks (${tasks.length} active engineering tasks)`}
              title={workUnavailable ? 'Daftar tugas belum dibuat di Agent HQ.' : `Active engineering tasks tracked across rooms (${tasks.length})`}
              className={`${level3ButtonBase} px-2 min-[1800px]:px-2 ${
                openDropdown === 'tasks' ? level3Open : level3Idle
              }`}
            >
              <ListTodo className="w-4 h-4 text-hq-muted shrink-0" />
              <span className={workUnavailable ? 'hidden min-[1440px]:inline' : 'hidden min-[1160px]:inline'}>Tasks</span>
              <span className="font-mono text-[12px] font-semibold text-hq-cyan tabular-nums">
                {workUnavailable ? '—' : tasks.length}
              </span>
            </button>

            {openDropdown === 'tasks' && (
              <div className="hq-popover-enter absolute right-0 mt-2.5 w-80 max-w-[calc(100vw-1rem)] rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_24px_56px_rgba(0,0,0,0.84)] p-3 z-50 overflow-hidden">
                <PrecisionCorners colorClass="border-hq-gold-warm/70" sizeClass="w-2.5 h-2.5" />
                <div className="flex items-center justify-between mb-2">
                  <span className="font-display text-[12px] font-bold text-hq-platinum">
                    Active Tasks ({workUnavailable ? '—' : tasks.length})
                  </span>
                  <span className="text-[10.5px] font-mono text-hq-muted">Workspace scope</span>
                </div>
                <div className="space-y-2">
                  {workUnavailable && (
                    <p className="text-[11.5px] text-hq-muted">Belum tersedia: daftar tugas belum dibuat di Agent HQ.</p>
                  )}
                  {tasks.map((t) => (
                    <button
                      key={t.id}
                      type="button"
                      onClick={() => {
                        onSelectRoomAndSession(findRoomForTask(t.room));
                        setOpenDropdown(null);
                      }}
                      className="w-full text-left p-2.5 rounded-lg bg-[#0F1E2D] hover:bg-hq-steel border border-hq-gunmetal/60 transition-colors cursor-pointer"
                    >
                      <div className="flex items-center justify-between text-[11px] font-mono text-hq-muted">
                        <span>{t.id}</span>
                        <span className={t.priority === 'high' ? 'text-hq-gold-warm' : 'text-hq-cyan'}>
                          {t.room}
                        </span>
                      </div>
                      <p className="text-[12px] text-hq-platinum font-medium mt-1 leading-snug">
                        {t.title}
                      </p>
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>

          {/* Formal WorkItem Approvals */}
          <div className="hidden md:block">
            <ApprovalsDropdown
              workItems={workItems}
              currentUsername={account.username}
              isOpen={openDropdown === 'approvals'}
              onToggle={() => toggleMenu('approvals')}
              onClose={() => setOpenDropdown(null)}
              onSelectWorkItem={onSelectWorkItem}
              unavailable={workUnavailable}
            />
          </div>
        </div>

        <span aria-hidden="true" className="hidden min-[1800px]:block w-[1px] h-5 bg-hq-gunmetal/55 mx-0.5" />

        {/* Group F — Contextual Utilities: View Layout + Account */}
        <div className="flex items-center gap-1 min-[1800px]:gap-1.5">
          {/* Contextual View / Layout Control */}
          <div className="relative">
            <button
              type="button"
              onClick={() => toggleMenu('view')}
              aria-expanded={openDropdown === 'view'}
              aria-label={`View · ${getViewSummary()}, layout options`}
              title={`Workspace layout controls (${getViewSummary()})`}
              className={`${level3ButtonBase} px-2 min-[1800px]:px-1.5 ${
                openDropdown === 'view' ? level3Open : level3Idle
              }`}
            >
              <SlidersHorizontal className="w-4 h-4 text-hq-gold-warm shrink-0" />
              <span className="font-display hidden min-[1440px]:inline">View</span>
              {' '}
              <span className="hidden 2xl:inline text-[11px] font-mono text-hq-muted">
                · {getViewSummary()}
              </span>
              <ChevronDown
                className={`w-3.5 h-3.5 text-hq-muted hidden sm:inline transition-transform duration-150 ${
                  openDropdown === 'view' ? 'rotate-180' : ''
                }`}
              />
            </button>

            {openDropdown === 'view' && (
              <div className="hq-popover-enter absolute right-0 mt-2.5 w-72 max-w-[calc(100vw-1rem)] rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_24px_56px_rgba(0,0,0,0.84)] py-2 z-50 overflow-hidden">
                <PrecisionCorners colorClass="border-hq-gold-warm/75" sizeClass="w-2.5 h-2.5" />

                <div className="px-3.5 py-1.5 border-b border-hq-gunmetal/45 flex items-center justify-between">
                  <span className="font-display text-[12px] font-bold text-hq-platinum">
                    {topSection === 'organization'
                      ? 'Organization View'
                      : workspaceTab === 'office'
                      ? 'Office Layout'
                      : workspaceTab === 'communication'
                      ? 'Communication Layout'
                      : 'Multi-Agent Layout'}
                  </span>
                  <span className="text-[10.5px] font-mono text-hq-gold-warm">
                    {getViewSummary()}
                  </span>
                </div>

                {topSection === 'organization' ? (
                  <div className="py-1">
                    {(
                      [
                        ['overview', 'Overview'],
                        ['people', 'People & Reviewers'],
                        ['agents', 'Agents & Sessions'],
                      ] as [OrgSubTab, string][]
                    ).map(([id, label]) => (
                      <button
                        key={id}
                        type="button"
                        onClick={() => {
                          onChangeOrgTab(id);
                          setOpenDropdown(null);
                        }}
                        className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                      >
                        <span>{label}</span>
                        {orgTab === id && <Check className="w-3.5 h-3.5 text-hq-gold-warm" />}
                      </button>
                    ))}
                  </div>
                ) : workspaceTab === 'office' ? (
                  <div className="py-1">
                    <button
                      type="button"
                      onClick={() => {
                        onSetOfficeLayoutMode('full');
                        setOpenDropdown(null);
                      }}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <Maximize2 className="w-4 h-4 text-hq-muted" />
                        <span>Full Office workspace</span>
                      </span>
                      {!splitView && !inspectorOpen && (
                        <Check className="w-3.5 h-3.5 text-hq-gold-warm" />
                      )}
                    </button>

                    <button
                      type="button"
                      onClick={() => {
                        onSetOfficeLayoutMode('split');
                        setOpenDropdown(null);
                      }}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <Columns2 className="w-4 h-4 text-hq-muted" />
                        <span>Office + Inspector split view</span>
                      </span>
                      {splitView && inspectorOpen && (
                        <Check className="w-3.5 h-3.5 text-hq-gold-warm" />
                      )}
                    </button>

                    <div className="my-1 border-t border-hq-gunmetal/45" />

                    <button
                      type="button"
                      onClick={() => onToggleInspector()}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <PanelRight className="w-4 h-4 text-hq-muted" />
                        <span>Session Inspector</span>
                      </span>
                      <span className="text-[11px] font-mono text-hq-muted">
                        {inspectorOpen ? 'Visible' : 'Hidden'}
                      </span>
                    </button>

                    <button
                      type="button"
                      disabled={!inspectorOpen}
                      onClick={() => onTogglePopout()}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel disabled:opacity-40 disabled:cursor-not-allowed flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        {expandedPopout ? (
                          <Minimize2 className="w-4 h-4 text-hq-muted" />
                        ) : (
                          <Maximize2 className="w-4 h-4 text-hq-muted" />
                        )}
                        <span>Expand inspector width</span>
                      </span>
                      <span className="text-[11px] font-mono text-hq-muted">
                        {expandedPopout ? 'Wide' : 'Default'}
                      </span>
                    </button>
                  </div>
                ) : workspaceTab === 'communication' ? (
                  <div className="py-1">
                    <button
                      type="button"
                      onClick={() => {
                        onSetOfficeLayoutMode('split');
                        if (!commNavigatorOpen) onToggleCommNavigator();
                        setOpenDropdown(null);
                      }}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <Columns2 className="w-4 h-4 text-hq-muted" />
                        <span>Three-column split workspace</span>
                      </span>
                      {commNavigatorOpen && inspectorOpen && (
                        <Check className="w-3.5 h-3.5 text-hq-gold-warm" />
                      )}
                    </button>

                    <button
                      type="button"
                      onClick={() => {
                        onFocusConversationOnly();
                        setOpenDropdown(null);
                      }}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <Maximize2 className="w-4 h-4 text-hq-muted" />
                        <span>Conversation focus</span>
                      </span>
                      {!commNavigatorOpen && !inspectorOpen && (
                        <Check className="w-3.5 h-3.5 text-hq-gold-warm" />
                      )}
                    </button>

                    <div className="my-1 border-t border-hq-gunmetal/45" />

                    <button
                      type="button"
                      onClick={() => onToggleCommNavigator()}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <PanelLeft className="w-4 h-4 text-hq-muted" />
                        <span>Session Navigator</span>
                      </span>
                      <span className="text-[11px] font-mono text-hq-muted">
                        {commNavigatorOpen ? 'Visible' : 'Hidden'}
                      </span>
                    </button>

                    <button
                      type="button"
                      onClick={() => onToggleInspector()}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <PanelRight className="w-4 h-4 text-hq-muted" />
                        <span>Context Inspector</span>
                      </span>
                      <span className="text-[11px] font-mono text-hq-muted">
                        {inspectorOpen ? 'Visible' : 'Hidden'}
                      </span>
                    </button>
                  </div>
                ) : (
                  <div className="py-1">
                    <div className="px-3.5 pt-1 pb-1 text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                      Grid Layout
                    </div>
                    {(
                      [
                        ['dual', 'Dual View', <Columns2 key="d" className="w-4 h-4 text-hq-muted" />],
                        ['quad', 'Quad View', <LayoutGrid key="q" className="w-4 h-4 text-hq-muted" />],
                        ['six', 'Six View', <Grid3X3 key="s" className="w-4 h-4 text-hq-muted" />],
                        ['focus', 'Focus View', <Maximize2 key="f" className="w-4 h-4 text-hq-muted" />],
                      ] as [MultiAgentLayout, string, React.ReactNode][]
                    ).map(([id, label, icon]) => (
                      <button
                        key={id}
                        type="button"
                        onClick={() => {
                          onChangeMultiAgentLayout(id);
                          setOpenDropdown(null);
                        }}
                        className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                      >
                        <span className="flex items-center gap-2">
                          {icon}
                          <span>{label}</span>
                        </span>
                        {multiAgentLayout === id && (
                          <Check className="w-3.5 h-3.5 text-hq-gold-warm" />
                        )}
                      </button>
                    ))}

                    <div className="my-1 border-t border-hq-gunmetal/45" />

                    <button
                      type="button"
                      onClick={() => onToggleMultiAgentNavigator()}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <PanelLeft className="w-4 h-4 text-hq-muted" />
                        <span>Session Navigator</span>
                      </span>
                      <span className="text-[11px] font-mono text-hq-muted">
                        {multiAgentNavigatorOpen ? 'Visible' : 'Hidden'}
                      </span>
                    </button>

                    <button
                      type="button"
                      onClick={() => onToggleMultiAgentInspector()}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <PanelRight className="w-4 h-4 text-hq-muted" />
                        <span>Context Inspector</span>
                      </span>
                      <span className="text-[11px] font-mono text-hq-muted">
                        {multiAgentInspectorOpen ? 'Visible' : 'Hidden'}
                      </span>
                    </button>

                    <div className="my-1 border-t border-hq-gunmetal/45" />

                    <button
                      type="button"
                      onClick={() => {
                        setOpenDropdown(null);
                        onOpenAddSessionPicker();
                      }}
                      className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-gold-primary hover:bg-hq-steel flex items-center gap-2 cursor-pointer font-medium"
                    >
                      <Plus className="w-4 h-4" />
                      <span>Add Session to Workspace</span>
                    </button>
                  </div>
                )}
              </div>
            )}
          </div>

          {/* Account Menu (Desktop / Tablet) */}
          <div className="relative hidden md:block">
            <button
              type="button"
              onClick={() => toggleMenu('account')}
              aria-expanded={openDropdown === 'account'}
              aria-label={`${account.username}, account menu of ${account.personName}`}
              title={`${account.personName} (${account.role})`}
              className={`${level3ButtonBase} px-2 min-[1800px]:px-2.5 ${
                openDropdown === 'account' ? level3Open : level3Idle
              }`}
            >
              <User className="w-4 h-4 text-hq-gold-warm shrink-0" />
              <span className="hidden min-[1600px]:inline">{account.username}</span>
            </button>

            {openDropdown === 'account' && (
              <div className="hq-popover-enter absolute right-0 mt-2.5 w-68 max-w-[calc(100vw-1rem)] rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_24px_56px_rgba(0,0,0,0.84)] py-2 z-50 overflow-hidden">
                <PrecisionCorners colorClass="border-hq-gold-warm/70" sizeClass="w-2.5 h-2.5" />
                <div className="px-3.5 py-2 border-b border-hq-gunmetal/45">
                  <div className="font-display text-[13px] font-bold text-hq-platinum">
                    {account.personName}
                  </div>
                  <div className="text-[11px] font-mono text-hq-muted">
                    @{account.username} · {account.role}
                  </div>
                </div>
                <div className="px-3.5 py-2 text-[11px] text-hq-muted flex items-center gap-2 border-b border-hq-gunmetal/35">
                  <ShieldCheck className="w-3.5 h-3.5 text-hq-green shrink-0" />
                  <span>Assigned reviewer for formal WorkItem approvals</span>
                </div>
                <button
                  type="button"
                  onClick={() => {
                    onChangeOrgTab('people');
                    onChangeTopSection('organization');
                    setOpenDropdown(null);
                  }}
                  className="w-full px-3.5 py-2 text-left text-[12px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                >
                  <span>View Operator Profile</span>
                  <ChevronRight className="w-3.5 h-3.5 text-hq-muted" />
                </button>
              </div>
            )}
          </div>

          {/* Mobile / Narrow Overflow Drawer Trigger */}
          <div className="relative md:hidden">
            <button
              type="button"
              onClick={() => toggleMenu('overflow')}
              aria-expanded={openDropdown === 'overflow'}
              aria-label="Open navigation and operational menu"
              className={`${level3ButtonBase} px-2 ${
                openDropdown === 'overflow' ? level3Open : level3Idle
              }`}
            >
              <MoreHorizontal className="w-4 h-4 text-hq-platinum" />
            </button>

            {openDropdown === 'overflow' && (
              <div className="hq-popover-enter absolute right-0 mt-2.5 w-72 max-w-[calc(100vw-1rem)] rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_24px_56px_rgba(0,0,0,0.84)] py-2 z-50 overflow-hidden">
                <PrecisionCorners colorClass="border-hq-gold-warm/75" sizeClass="w-2.5 h-2.5" />

                <div className="px-3.5 py-2 border-b border-hq-gunmetal/45 flex items-center justify-between">
                  <div>
                    <div className="font-display text-[12.5px] font-bold text-hq-platinum">
                      {account.personName}
                    </div>
                    <div className="text-[10.5px] font-mono text-hq-muted">
                      @{account.username} · {account.role}
                    </div>
                  </div>
                </div>

                <div className="px-3.5 pt-2 pb-1 text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                  Management
                </div>
                <button
                  type="button"
                  onClick={() => {
                    onChangeTopSection('command-center');
                    setOpenDropdown(null);
                  }}
                  className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                >
                  <span className="flex items-center gap-2">
                    <LayoutGrid className="w-4 h-4 text-hq-gold-warm" />
                    <span>Command Center</span>
                  </span>
                  {topSection === 'command-center' && (
                    <Check className="w-3.5 h-3.5 text-hq-gold-warm" />
                  )}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onChangeOrgTab('overview');
                    onChangeTopSection('organization');
                    setOpenDropdown(null);
                  }}
                  className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                >
                  <span className="flex items-center gap-2">
                    <Building2 className="w-4 h-4 text-hq-green" />
                    <span>Organization</span>
                  </span>
                  {topSection === 'organization' && (
                    <Check className="w-3.5 h-3.5 text-hq-gold-warm" />
                  )}
                </button>

                <div className="my-1.5 border-t border-hq-gunmetal/45" />
                <div className="px-3.5 pt-0.5 pb-1 text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                  Operations
                </div>
                <button
                  type="button"
                  onClick={() => {
                    onChangeTopSection('command-center');
                    onChangeWorkspaceTab('communication');
                    setOpenDropdown(null);
                  }}
                  className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                >
                  <span className="flex items-center gap-2">
                    <Terminal className="w-4 h-4 text-hq-muted" />
                    <span>Sesi Runtime</span>
                  </span>
                  <span className="font-mono text-[11px] text-hq-platinum tabular-nums">
                    {counts?.total ?? activeSessionsCount}
                  </span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    if (workItems[0]) {
                      onSelectWorkItem(
                        workItems.find((w) => w.reviewStatus === 'pending') ?? workItems[0]
                      );
                    }
                    setOpenDropdown(null);
                  }}
                  className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                >
                  <span className="flex items-center gap-2">
                    <CheckSquare className="w-4 h-4 text-hq-gold-warm" />
                    <span>WorkItem Approvals</span>
                  </span>
                  <span className="font-mono text-[11px] text-hq-gold-warm tabular-nums">
                    {pendingApprovalsCount}
                  </span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    if (tasks[0]) {
                      onSelectRoomAndSession(findRoomForTask(tasks[0].room));
                    }
                    setOpenDropdown(null);
                  }}
                  className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between cursor-pointer"
                >
                  <span className="flex items-center gap-2">
                    <ListTodo className="w-4 h-4 text-hq-cyan" />
                    <span>Active Tasks{workUnavailable ? ' (belum tersedia)' : ''}</span>
                  </span>
                  <span className="font-mono text-[11px] text-hq-cyan tabular-nums">
                    {tasks.length}
                  </span>
                </button>

                <div className="my-1.5 border-t border-hq-gunmetal/45" />
                <button
                  type="button"
                  onClick={() => {
                    onResetLayout();
                    setOpenDropdown(null);
                  }}
                  className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center gap-2 cursor-pointer"
                >
                  <RotateCcw className="w-4 h-4 text-hq-muted" />
                  <span>Reset floorplan view</span>
                </button>
                <button
                  type="button"
                  onClick={handleExportTranscript}
                  className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center gap-2 cursor-pointer"
                >
                  <Download className="w-4 h-4 text-hq-muted" />
                  <span>Export transcript JSON</span>
                </button>
              </div>
            )}
          </div>
        </div>
      </div>
    </header>
  );
}
