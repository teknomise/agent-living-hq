import { useState, useRef, useEffect } from 'react';
import { SessionBadgeMark } from './SessionBadgeMark';
import {
  Blocks,
  Plus,
  Maximize2,
  Minimize2,
  ArrowLeft,
  ArrowRight,
  X,
  Link2Off,
  AlertTriangle,
  Building,
} from 'lucide-react';
import {
  AgentSession,
  AttentionRequest,
  EvidenceRecord,
  MultiAgentLayout,
  RequestDecisionActions,
  SessionDraftState,
  TaskItem,
  WorkItem,
  WorkspacePanelSlot,
} from '../types/agentHq';
import { SessionNavigator } from './SessionNavigator';
import { ConversationTimeline, MessageComposer } from './ConversationTimeline';
import { getRequestTypeMeta } from './RequestStatusIndicator';
import { ContextInspectorTab, SessionContextInspector } from './CommunicationWorkspace';
import { PrecisionCorners } from './ui/IndustrialPrimitives';
import { getPrimaryAttention } from '../lib/attention';

interface MultiAgentWorkspaceProps extends RequestDecisionActions {
  sessions: AgentSession[];
  activeSessionId: string;
  currentUsername: string;
  attentionRequests: AttentionRequest[];
  workItems: WorkItem[];
  evidenceRecords: EvidenceRecord[];
  tasks: TaskItem[];
  layout: MultiAgentLayout;
  previousLayout: Exclude<MultiAgentLayout, 'focus'>;
  panels: WorkspacePanelSlot[];
  focusedPanelId: string | null;
  navigatorOpen: boolean;
  onToggleNavigator: () => void;
  addPickerOpen: boolean;
  onSetAddPickerOpen: (open: boolean) => void;
  inspectorOpen: boolean;
  onToggleInspector: () => void;
  highlightedRequestId: string | null;
  scrollTrigger: number;
  sessionDrafts: Record<string, SessionDraftState>;
  pendingUnopenedRequest: AttentionRequest | null;
  onDismissPendingUnopenedRequest: () => void;
  onOpenRequestedSession: (req: AttentionRequest) => void;
  onDraftChange: (sessionId: string, next: SessionDraftState) => void;
  onFocusPanel: (panelId: string, sessionId: string) => void;
  onAssignPanelSession: (panelId: string, sessionId: string) => void;
  onReorderPanel: (panelId: string, direction: -1 | 1) => void;
  onClosePanel: (panelId: string) => void;
  onAddSessionToWorkspace: (sessionId: string) => void;
  onRemoveSessionFromWorkspace: (sessionId: string) => void;
  onToggleFocusPanel: (panelId: string) => void;
  onFocusRequestInSession: (req: AttentionRequest) => void;
  onOpenOrganization: () => void;
  onSendMessage: (sessionId: string, text: string) => void;
}

function getStatusPillStyle(status: AgentSession['status'], badge?: AgentSession['stateBadge']): { label: string; classes: string } {
  if (badge?.label === 'DATA LAMA') return { label: 'Data lama', classes: 'bg-[#2A2416] border-hq-gold-warm/60 text-hq-gold-warm' };
  switch (status) {
    case 'needs-you':
      return {
        label: 'Needs you',
        classes: 'bg-[#2A2213] border-hq-gold-warm/80 text-hq-gold-primary',
      };
    case 'live':
      return {
        label: 'Live',
        classes: 'bg-[#0D221A] border-hq-green/45 text-hq-green',
      };
    case 'queued':
      return {
        label: 'Antre',
        classes: 'bg-transparent border-dashed border-hq-muted text-hq-platinum',
      };
    case 'idle':
      return {
        label: 'Diam',
        classes: 'bg-[#122232] border-hq-gunmetal/70 text-hq-platinum',
      };
    case 'historical':
      return {
        label: 'Riwayat',
        classes: 'bg-[#0F1E2D] border-hq-gunmetal/55 text-hq-muted',
      };
    case 'disconnected':
      return {
        label: 'Terputus',
        classes: 'bg-[#261216] border-hq-red/45 text-hq-red',
      };
  }
}

function getPrimaryAttentionForSession(
  sessionId: string,
  attentionRequests: AttentionRequest[]
): { primary?: AttentionRequest; count: number } {
  return getPrimaryAttention(attentionRequests, sessionId);
}

export function MultiAgentWorkspace({
  sessions,
  activeSessionId,
  currentUsername,
  attentionRequests,
  workItems,
  evidenceRecords,
  tasks,
  layout,
  previousLayout,
  panels,
  focusedPanelId,
  navigatorOpen,
  onToggleNavigator,
  addPickerOpen,
  onSetAddPickerOpen,
  inspectorOpen,
  onToggleInspector,
  highlightedRequestId,
  scrollTrigger,
  sessionDrafts,
  pendingUnopenedRequest,
  onDismissPendingUnopenedRequest,
  onOpenRequestedSession,
  onDraftChange,
  onFocusPanel,
  onAssignPanelSession,
  onReorderPanel,
  onClosePanel,
  onAddSessionToWorkspace,
  onRemoveSessionFromWorkspace,
  onToggleFocusPanel,
  onFocusRequestInSession,
  onOpenOrganization,
  onSendMessage,
  onPermissionDecision,
  onUserInputReply,
  onResolveBlockedRequest,
  onWorkReviewDecision,
}: MultiAgentWorkspaceProps) {
  const [contextTab, setContextTab] = useState<ContextInspectorTab>('overview');
  const addPickerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!addPickerOpen) return;
    const handleOutside = (e: MouseEvent) => {
      if (addPickerRef.current && !addPickerRef.current.contains(e.target as Node)) {
        onSetAddPickerOpen(false);
      }
    };
    const handleEscape = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onSetAddPickerOpen(false);
      }
    };
    window.addEventListener('mousedown', handleOutside);
    window.addEventListener('keydown', handleEscape);
    return () => {
      window.removeEventListener('mousedown', handleOutside);
      window.removeEventListener('keydown', handleEscape);
    };
  }, [addPickerOpen, onSetAddPickerOpen]);

  const panelSlotsWithSession = panels
    .map((slot) => ({
      slot,
      session: sessions.find((s) => s.id === slot.sessionId),
    }))
    .filter((entry): entry is { slot: WorkspacePanelSlot; session: AgentSession } =>
      Boolean(entry.session)
    );

  const openSessionIds = panelSlotsWithSession.map((e) => e.session.id);

  const maxPanelsForLayout =
    layout === 'focus' ? 1 : layout === 'dual' ? 2 : layout === 'quad' ? 4 : 6;

  const visiblePanels =
    layout === 'focus'
      ? (() => {
          const match =
            panelSlotsWithSession.find((p) => p.slot.panelId === focusedPanelId) ??
            panelSlotsWithSession.find((p) => p.session.id === activeSessionId) ??
            panelSlotsWithSession[0];
          return match ? [match] : [];
        })()
      : panelSlotsWithSession.slice(0, maxPanelsForLayout);

  const focusedEntry =
    panelSlotsWithSession.find((p) => p.slot.panelId === focusedPanelId) ??
    panelSlotsWithSession.find((p) => p.session.id === activeSessionId) ??
    visiblePanels[0];

  const inspectorSession =
    focusedEntry?.session ?? sessions.find((s) => s.id === activeSessionId) ?? sessions[0];

  const gridClass =
    layout === 'focus'
      ? 'grid-cols-1'
      : layout === 'dual'
      ? 'grid-cols-1 lg:grid-cols-2'
      : layout === 'quad'
      ? 'grid-cols-1 md:grid-cols-2 md:auto-rows-fr'
      : 'grid-cols-1 md:grid-cols-2 2xl:grid-cols-3 md:auto-rows-fr';

  const handleNavigatorSelectSession = (sessionId: string) => {
    const existingPanel = panelSlotsWithSession.find((p) => p.session.id === sessionId);
    if (existingPanel) {
      onFocusPanel(existingPanel.slot.panelId, sessionId);
    } else {
      onAddSessionToWorkspace(sessionId);
    }
  };

  if (sessions.length === 0) {
    // E02 truthful empty state (see CommunicationWorkspace).
    return (
      <div className="flex-1 min-h-0 flex flex-col overflow-hidden bg-hq-deep">
        <div className="flex-1 flex items-center justify-center p-6">
          <div className="max-w-md text-center space-y-2">
            <p className="text-hq-platinum font-semibold">Belum ada sesi</p>
            <p className="text-sm text-hq-platinum/70">
              Multi-agent workspace kosong sampai runtime native terhubung di E03.
            </p>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="flex-1 min-h-0 flex flex-col overflow-hidden bg-hq-deep">
      {/* Main Region: Collapsible Navigator + Parallel Grid + Optional Context Inspector */}
      <div className="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden">
        {navigatorOpen && (
          <SessionNavigator
            sessions={sessions}
            activeSessionId={inspectorSession?.id ?? activeSessionId}
            attentionRequests={attentionRequests}
            onSelectSession={handleNavigatorSelectSession}
            openSessionIds={openSessionIds}
            onAddSessionToWorkspace={onAddSessionToWorkspace}
            onRemoveSessionFromWorkspace={onRemoveSessionFromWorkspace}
            onOpenAddSessionPicker={() => onSetAddPickerOpen(true)}
            onOpenOrganization={onOpenOrganization}
            onCollapse={onToggleNavigator}
          />
        )}

        {/* Parallel Conversation Workspace — full vertical height reclaimed */}
        <section className="relative flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden bg-[#07111C]">
          {/* Floating Discovered Sessions Picker when triggered from View menu, Session Navigator, or Empty State */}
          {addPickerOpen && (
            <div
              ref={addPickerRef}
              className="hq-popover-enter absolute right-3 top-3 z-40 w-[336px] max-w-[calc(100%-1.5rem)] rounded-xl hq-surface-panel border border-hq-gold-warm/65 shadow-[0_22px_52px_rgba(0,0,0,0.82)] overflow-hidden"
            >
              <PrecisionCorners colorClass="border-hq-gold-warm/85" sizeClass="w-2.5 h-2.5" />
              <div className="px-3.5 py-2.5 hq-surface-header border-b border-hq-gunmetal/50 flex items-center justify-between">
                <div>
                  <span className="font-display text-[12px] font-bold uppercase tracking-wider text-hq-platinum">
                    Add Session to Workspace
                  </span>
                  <div className="text-[10.5px] font-mono text-hq-muted">
                    {openSessionIds.length} open in parallel grid
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => onSetAddPickerOpen(false)}
                  aria-label="Close session picker"
                  className="p-1 rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel cursor-pointer"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
              <div className="max-h-72 overflow-y-auto divide-y divide-hq-gunmetal/35">
                {sessions.map((s) => {
                  const isOpen = openSessionIds.includes(s.id);
                  const isLinked = Boolean(s.runtime || (s.agentId && s.agentName));
                  const statusPill = getStatusPillStyle(s.status, s.stateBadge);
                  return (
                    <button
                      key={s.id}
                      type="button"
                      onClick={() => {
                        onAddSessionToWorkspace(s.id);
                        onSetAddPickerOpen(false);
                      }}
                      className="w-full px-3.5 py-2.5 text-left hover:bg-hq-steel/70 flex items-center justify-between gap-2 transition-colors cursor-pointer"
                    >
                      <div className="min-w-0">
                        <div className="text-[12.5px] font-semibold text-hq-platinum truncate">
                          {isLinked ? `${s.agentName} · ${s.project}` : `Session ${s.id.slice(0, 8)}`}
                        </div>
                        <div className="text-[10.5px] font-mono text-hq-muted truncate">
                          {s.id.slice(0, 8)} · {s.runtimeProvider}
                        </div>
                      </div>
                      <div className="flex items-center gap-1.5 shrink-0">
                        <span
                          className={`px-1.5 py-0.5 rounded border text-[10px] font-mono ${statusPill.classes}`}
                        >
                          {statusPill.label}
                        </span>
                        <span className="text-[10.5px] font-semibold px-1.5 py-0.5 rounded bg-hq-steel text-hq-gold-primary">
                          {isOpen ? 'Focus' : '+ Open'}
                        </span>
                      </div>
                    </button>
                  );
                })}
              </div>
              <div className="px-3.5 py-2 border-t border-hq-gunmetal/45 bg-hq-deep">
                <button
                  type="button"
                  onClick={() => {
                    onSetAddPickerOpen(false);
                    onOpenOrganization();
                  }}
                  className="w-full text-left text-[11px] text-hq-platinum hover:text-hq-gold-primary flex items-center justify-between cursor-pointer transition-colors"
                >
                  <span className="inline-flex items-center gap-1.5">
                    <Building className="w-3.5 h-3.5 text-hq-gold-warm" />
                    <span>Manage & register agents in Organization</span>
                  </span>
                  <span className="font-mono">→</span>
                </button>
              </div>
            </div>
          )}
          {/* Non-disruptive prompt when Needs You item belongs to a session not currently open */}
          {pendingUnopenedRequest && (
            <div className="mx-3 mt-3 px-3.5 py-2.5 rounded-xl bg-gradient-to-b from-[#2A2213] to-[#1A150B] border border-hq-gold-warm/85 flex flex-wrap items-center justify-between gap-2.5 shrink-0 hq-popover-enter">
              <div className="flex items-center gap-2 text-[12px] text-hq-platinum min-w-0">
                <AlertTriangle className="w-4 h-4 text-hq-gold-primary shrink-0" />
                <span className="truncate">
                  <strong className="font-semibold text-[#FFE394]">{pendingUnopenedRequest.agentLabel}</strong> has a{' '}
                  <span className="font-mono text-hq-gold-primary">
                    {getRequestTypeMeta(pendingUnopenedRequest.type).shortLabel}
                  </span>{' '}
                  request and is not currently open in this grid.
                </span>
              </div>
              <div className="flex items-center gap-2 shrink-0">
                <button
                  type="button"
                  onClick={() => onOpenRequestedSession(pendingUnopenedRequest)}
                  className="px-2.5 py-1 rounded-md bg-hq-gold-primary hover:bg-[#FFD466] text-hq-deep text-[11.5px] font-bold cursor-pointer transition-colors"
                >
                  Open in Workspace
                </button>
                <button
                  type="button"
                  onClick={onDismissPendingUnopenedRequest}
                  className="px-2 py-1 rounded-md bg-[#122232] hover:bg-hq-steel text-hq-platinum text-[11.5px] cursor-pointer transition-colors"
                >
                  Dismiss
                </button>
              </div>
            </div>
          )}

          {/* Mobile Quick Switcher Strip for Parallel Panels */}
          {panelSlotsWithSession.length > 1 && layout !== 'focus' && (
            <div className="md:hidden px-3 pt-2.5 flex items-center gap-1.5 overflow-x-auto shrink-0">
              {visiblePanels.map(({ slot, session }) => {
                const isFocused = focusedEntry?.slot.panelId === slot.panelId;
                return (
                  <button
                    key={slot.panelId}
                    type="button"
                    onClick={() => {
                      onFocusPanel(slot.panelId, session.id);
                      onToggleFocusPanel(slot.panelId);
                    }}
                    className={`px-2.5 py-1 rounded-md text-[11px] font-medium whitespace-nowrap border cursor-pointer ${
                      isFocused
                        ? 'bg-[#2A2213] border-hq-gold-warm text-hq-gold-primary'
                        : 'bg-[#122232] border-hq-gunmetal/60 text-hq-platinum'
                    }`}
                  >
                    {session.agentName ?? `Session ${session.id.slice(0, 8)}`}
                  </button>
                );
              })}
            </div>
          )}

          {visiblePanels.length === 0 ? (
            <div className="flex-1 flex items-center justify-center p-6">
              <div className="relative max-w-md w-full rounded-xl hq-surface-panel border border-hq-gunmetal/70 p-6 text-center space-y-4">
                <PrecisionCorners colorClass="border-hq-gold-warm/60" />
                <div className="w-10 h-10 rounded-xl bg-hq-steel border border-hq-gold-warm/50 flex items-center justify-center mx-auto">
                  <Blocks className="w-5 h-5 text-hq-gold-primary" />
                </div>
                <div className="space-y-1">
                  <h3 className="font-display text-[14.5px] font-bold text-hq-platinum">
                    No Sessions Open in Parallel Workspace
                  </h3>
                  <p className="text-[12px] text-hq-muted">
                    Select sessions from the Session Navigator or add one below to monitor
                    conversations side-by-side. Closing panels never terminates sessions.
                  </p>
                </div>
                <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
                  <button
                    type="button"
                    onClick={() => onSetAddPickerOpen(true)}
                    className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg bg-hq-gold-primary hover:bg-[#FFD466] text-hq-deep text-[12px] font-bold cursor-pointer transition-colors"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    <span>Add Session to Workspace</span>
                  </button>
                </div>
              </div>
            </div>
          ) : (
            <div
              className={`flex-1 min-h-0 p-3 grid gap-3 overflow-y-auto md:overflow-hidden ${gridClass}`}
            >
              {visiblePanels.map(({ slot, session }, idx) => {
                const isFocused = focusedEntry?.slot.panelId === slot.panelId;
                const isLinkedAgent = Boolean(session.runtime || (session.agentId && session.agentName));
                const statusPill = getStatusPillStyle(session.status, session.stateBadge);
                const { primary: primaryAttention, count: pendingCount } =
                  getPrimaryAttentionForSession(session.id, attentionRequests);
                const attentionMeta = primaryAttention
                  ? getRequestTypeMeta(primaryAttention.type)
                  : null;
                const otherOpenSessions = new Set(
                  panelSlotsWithSession
                    .filter((p) => p.slot.panelId !== slot.panelId)
                    .map((p) => p.session.id)
                );

                const attentionStripClasses =
                  primaryAttention?.type === 'user_input_required'
                    ? 'bg-[#171226] hover:bg-[#201936] border-hq-violet/45 text-[#DDD6FE]'
                    : primaryAttention?.type === 'work_ready_for_review'
                    ? 'bg-[#0C1F18] hover:bg-[#112A20] border-hq-green/40 text-[#A7F3D0]'
                    : 'bg-[#1D170B] hover:bg-[#271F0F] border-hq-gold-warm/55 text-[#FFE394]';

                return (
                  <article
                    key={slot.panelId}
                    onMouseDown={() => {
                      if (!isFocused) {
                        onFocusPanel(slot.panelId, session.id);
                      }
                    }}
                    className={`relative flex flex-col min-h-[340px] md:min-h-0 h-full rounded-xl bg-hq-canvas border overflow-hidden transition-all duration-150 ${
                      isFocused
                        ? 'border-hq-gold-warm shadow-[0_0_0_1px_rgba(216,181,107,0.22),0_12px_32px_rgba(0,0,0,0.45)]'
                        : pendingCount > 0
                        ? 'border-hq-gold-warm/55 hover:border-hq-gold-warm'
                        : 'border-hq-gunmetal/55 hover:border-hq-muted/70'
                    }`}
                  >
                    {isFocused && <PrecisionCorners colorClass="border-hq-gold-primary/85" sizeClass="w-2 h-2" />}

                    {/* Panel Header */}
                    <header className="px-3 py-2 border-b border-hq-gunmetal/45 hq-surface-header hq-brushed-overlay flex flex-wrap items-center justify-between gap-2 shrink-0">
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <div className="flex items-center gap-1.5 min-w-0">
                          <SessionBadgeMark badge={session.stateBadge} />
                          <span className="font-display text-[12.5px] font-bold text-hq-platinum truncate">
                            {isLinkedAgent
                              ? `${session.agentName} · ${session.project}`
                              : `Session ${session.id.slice(0, 8)}`}
                          </span>
                          {!isLinkedAgent && (
                            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-hq-steel border border-hq-gunmetal/70 text-[10px] text-hq-platinum shrink-0">
                              <Link2Off className="w-2.5 h-2.5 text-hq-muted" />
                              Unlinked
                            </span>
                          )}
                        </div>

                        <div className="flex flex-wrap items-center gap-1.5 text-[10.5px] font-mono text-hq-muted">
                          <span>{session.id.slice(0, 8)}</span>
                          <span aria-hidden="true">·</span>
                          <span>{session.runtimeProvider}</span>
                          <span aria-hidden="true">·</span>
                          <span className="truncate max-w-[120px]">{session.project}</span>
                          <span
                            className={`inline-flex items-center px-1.5 py-[1px] rounded-full border text-[9.5px] ${statusPill.classes}`}
                          >
                            {statusPill.label}
                          </span>
                        </div>
                      </div>

                      {/* Per-Panel Controls */}
                      <div className="flex items-center gap-1 shrink-0">
                        <select
                          aria-label="Select session for panel"
                          value={session.id}
                          onChange={(e) => onAssignPanelSession(slot.panelId, e.target.value)}
                          className="max-w-[112px] xl:max-w-[138px] px-1.5 py-1 rounded bg-hq-deep border border-hq-gunmetal/70 text-[11px] text-hq-platinum focus:outline-none focus:border-hq-gold-primary cursor-pointer"
                        >
                          {sessions.map((candidate) => {
                            const takenElsewhere = otherOpenSessions.has(candidate.id);
                            const label = candidate.agentName
                              ? `${candidate.agentName} (${candidate.project})`
                              : `Session ${candidate.id.slice(0, 8)}`;
                            return (
                              <option
                                key={candidate.id}
                                value={candidate.id}
                                disabled={takenElsewhere}
                              >
                                {takenElsewhere ? `${label} — Open` : label}
                              </option>
                            );
                          })}
                        </select>

                        {layout !== 'focus' && panelSlotsWithSession.length > 1 && (
                          <span className="hidden xl:inline-flex items-center gap-1">
                            <button
                              type="button"
                              disabled={idx === 0}
                              onClick={() => onReorderPanel(slot.panelId, -1)}
                              aria-label="Move panel earlier"
                              title="Move panel earlier"
                              className="p-1 rounded hover:bg-hq-elevated text-hq-muted hover:text-hq-platinum disabled:opacity-30 disabled:cursor-not-allowed cursor-pointer"
                            >
                              <ArrowLeft className="w-3.5 h-3.5" />
                            </button>
                            <button
                              type="button"
                              disabled={idx === visiblePanels.length - 1}
                              onClick={() => onReorderPanel(slot.panelId, 1)}
                              aria-label="Move panel later"
                              title="Move panel later"
                              className="p-1 rounded hover:bg-hq-elevated text-hq-muted hover:text-hq-platinum disabled:opacity-30 disabled:cursor-not-allowed cursor-pointer"
                            >
                              <ArrowRight className="w-3.5 h-3.5" />
                            </button>
                          </span>
                        )}

                        <button
                          type="button"
                          onClick={() => onToggleFocusPanel(slot.panelId)}
                          aria-label={layout === 'focus' ? 'Exit Focus View' : 'Expand panel to Focus View'}
                          title={
                            layout === 'focus'
                              ? `Exit Focus View (return to ${previousLayout})`
                              : 'Expand panel to Focus View'
                          }
                          className="p-1 rounded hover:bg-hq-elevated text-hq-platinum hover:text-hq-gold-primary cursor-pointer"
                        >
                          {layout === 'focus' ? (
                            <Minimize2 className="w-3.5 h-3.5" />
                          ) : (
                            <Maximize2 className="w-3.5 h-3.5" />
                          )}
                        </button>

                        <button
                          type="button"
                          onClick={() => onClosePanel(slot.panelId)}
                          aria-label="Close panel"
                          title="Close panel (session continues running)"
                          className="p-1 rounded hover:bg-hq-elevated text-hq-muted hover:text-hq-red cursor-pointer"
                        >
                          <X className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </header>

                    {/* Explicit Attention Strip for Panel */}
                    {primaryAttention && attentionMeta && (
                      <button
                        type="button"
                        onClick={() => {
                          onFocusPanel(slot.panelId, session.id);
                          onFocusRequestInSession(primaryAttention);
                        }}
                        className={`px-3 py-1.5 border-b flex items-center justify-between gap-2 text-left transition-colors cursor-pointer shrink-0 ${attentionStripClasses}`}
                      >
                        <span className="flex items-center gap-1.5 min-w-0 text-[11px] font-semibold">
                          {attentionMeta.icon}
                          <span className="truncate">
                            {attentionMeta.label} · {primaryAttention.description}
                          </span>
                        </span>
                        <span className="text-[10px] font-mono shrink-0 opacity-90">
                          {pendingCount > 1 ? `+${pendingCount - 1} more · ` : ''}Jump ↓
                        </span>
                      </button>
                    )}

                    {/* Independent Scrollable Timeline */}
                    <ConversationTimeline
                      session={session}
                      currentUsername={currentUsername}
                      attentionRequests={attentionRequests}
                      workItems={workItems}
                      highlightedRequestId={
                        isFocused || session.id === activeSessionId ? highlightedRequestId : null
                      }
                      scrollTrigger={scrollTrigger}
                      wideLayout={layout === 'focus'}
                      compact={layout !== 'focus'}
                      onViewEvidence={() => {
                        onFocusPanel(slot.panelId, session.id);
                        setContextTab('evidence');
                        if (!inspectorOpen) onToggleInspector();
                      }}
                      onPermissionDecision={onPermissionDecision}
                      onUserInputReply={onUserInputReply}
                      onResolveBlockedRequest={onResolveBlockedRequest}
                      onWorkReviewDecision={onWorkReviewDecision}
                    />

                    {/* Draft-Isolated Composer */}
                    <MessageComposer
                      session={session}
                      wideLayout={layout === 'focus'}
                      compact={layout !== 'focus'}
                      draft={sessionDrafts[session.id]}
                      onDraftChange={onDraftChange}
                      onSendMessage={onSendMessage}
                    />
                  </article>
                );
              })}
            </div>
          )}
        </section>

        {/* Optional Collapsible Context Inspector */}
        {inspectorOpen && inspectorSession && (
          <SessionContextInspector
            session={inspectorSession}
            currentUsername={currentUsername}
            contextTab={contextTab}
            onChangeContextTab={setContextTab}
            attentionRequests={attentionRequests}
            workItems={workItems}
            evidenceRecords={evidenceRecords}
            tasks={tasks}
            highlightedRequestId={highlightedRequestId}
            onClose={onToggleInspector}
            onFocusRequestInSession={onFocusRequestInSession}
            onWorkReviewDecision={onWorkReviewDecision}
          />
        )}
      </div>
    </div>
  );
}
