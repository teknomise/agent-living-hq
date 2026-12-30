import { ContinuityPanel } from './ContinuityPanel';
import { AttentionCards } from './AttentionCards';
import { RuntimePermissionCards } from './RuntimePermissionCards';
import { useState, type ReactNode } from 'react';
import {
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  X,
  Briefcase,
  GitBranch,
  ShieldCheck,
  UserCheck,
  LayoutList,
  Link2Off,
  Bot,
  Terminal,
  ArrowUpRight,
  CheckCircle2,
  Clock,
  Square,
} from 'lucide-react';
import {
  AgentSession,
  AttentionRequest,
  EvidenceRecord,
  RequestDecisionActions,
  SessionDraftState,
  TaskItem,
  WorkItem,
} from '../types/agentHq';
import { SessionNavigator } from './SessionNavigator';
import {
  ConversationTimeline,
  MessageComposer,
  SessionContextContent,
} from './ConversationTimeline';
import { getRequestTypeMeta, RequestStatusIndicator } from './RequestStatusIndicator';
import { getUnresolvedRequests } from '../lib/attention';

export type ContextInspectorTab = 'overview' | 'work' | 'files' | 'evidence' | 'session';

interface CommunicationWorkspaceProps extends RequestDecisionActions {
  sessions: AgentSession[];
  activeSession: AgentSession | undefined;
  currentUsername: string;
  attentionRequests: AttentionRequest[];
  workItems: WorkItem[];
  evidenceRecords: EvidenceRecord[];
  tasks: TaskItem[];
  navigatorOpen: boolean;
  onToggleNavigator: () => void;
  inspectorOpen: boolean;
  onToggleInspector: () => void;
  highlightedRequestId: string | null;
  scrollTrigger: number;
  onSelectSession: (sessionId: string) => void;
  onFocusRequestInSession: (req: AttentionRequest) => void;
  draft?: SessionDraftState;
  onDraftChange?: (sessionId: string, next: SessionDraftState) => void;
  onSendMessage: (sessionId: string, text: string) => void;
  /** E03: stop the running native execution (cancellation goes through the Executor). */
  onStopSession?: (sessionId: string) => void;
  onReplyPermission?: (sessionId: string, requestId: string, decision: 'once' | 'reject') => void;
  actionBusy?: boolean;
  /** E03: when present, replaces the conversation area with the new-session form. */
  newSession?: ReactNode;
}

export function CommunicationWorkspace({
  sessions,
  activeSession,
  currentUsername,
  attentionRequests,
  workItems,
  evidenceRecords,
  tasks,
  navigatorOpen,
  onToggleNavigator,
  inspectorOpen,
  onToggleInspector,
  highlightedRequestId,
  scrollTrigger,
  onSelectSession,
  onFocusRequestInSession,
  draft,
  onDraftChange,
  onSendMessage,
  onStopSession,
  onReplyPermission,
  actionBusy = false,
  newSession,
  onPermissionDecision,
  onUserInputReply,
  onResolveBlockedRequest,
  onWorkReviewDecision,
}: CommunicationWorkspaceProps) {
  const [contextTab, setContextTab] = useState<ContextInspectorTab>('overview');
  if (newSession) {
    return (
      <div className="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden bg-hq-deep">
        {sessions.length > 0 && navigatorOpen && (
          <SessionNavigator
            sessions={sessions}
            activeSessionId={activeSession?.id ?? ''}
            attentionRequests={attentionRequests}
            onSelectSession={onSelectSession}
            onCollapse={onToggleNavigator}
          />
        )}
        {newSession}
      </div>
    );
  }
  if (!activeSession) {
    // E02 truthful empty state: no native session exists yet (native
    // execution arrives in E03). Never fabricate one.
    return (
      <div className="flex-1 min-h-0 flex flex-col overflow-hidden bg-hq-deep">
        <div className="flex-1 flex items-center justify-center p-6">
          <div className="max-w-md text-center space-y-2">
            <p className="text-hq-platinum font-semibold">Belum ada sesi</p>
            <p className="text-sm text-hq-platinum/70">
              Workspace dan profil aktual tersedia dari backend. Sesi agent native akan
              terhubung pada milestone E03.
            </p>
          </div>
        </div>
      </div>
    );
  }
  const isLinkedAgent = Boolean(activeSession.runtime || (activeSession.agentId && activeSession.agentName));
  const sessionTitle = isLinkedAgent
    ? `${activeSession.agentName} · ${activeSession.project}`
    : `Unlinked Session · ${activeSession.id.slice(0, 8)}`;

  return (
    <div className="flex-1 min-h-0 flex flex-col overflow-hidden bg-hq-deep">
      {/* Three-Column Coordinated Workspace — full vertical height reclaimed */}
      <div className="flex-1 min-h-0 flex flex-col md:flex-row overflow-y-auto md:overflow-hidden">
      {/* Left Region: Collapsible Session Navigator */}
      {navigatorOpen && (
        <SessionNavigator
          sessions={sessions}
          activeSessionId={activeSession.id}
          attentionRequests={attentionRequests}
          onSelectSession={onSelectSession}
          onCollapse={onToggleNavigator}
        />
      )}

      {/* Center Region: Expanded Conversation Workspace */}
      <section className="flex-1 min-w-0 flex flex-col bg-hq-deep min-h-[460px] md:min-h-0">
        {/* Session Conversation Header */}
        <div className="px-4 py-3 border-b border-hq-gunmetal/55 hq-surface-header hq-brushed-overlay flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            {!navigatorOpen && (
              <button
                type="button"
                onClick={onToggleNavigator}
                aria-label="Expand Session Navigator"
                title="Show Session Navigator"
                className="p-1.5 rounded-lg bg-[#122232] hover:bg-hq-steel border border-hq-gunmetal/65 text-hq-gold-warm hover:text-hq-gold-primary transition-colors cursor-pointer shrink-0"
              >
                <PanelLeftOpen className="w-4 h-4" />
              </button>
            )}
            <div className="min-w-0">
            <div className="flex items-center gap-2 min-w-0">
              {activeSession.status === 'live' && (
                <span
                  title="Executor melaporkan proses OpenCode aktif"
                  className="inline-flex items-center px-1.5 py-0.5 rounded text-[10px] font-bold tracking-wider uppercase shrink-0 bg-[#D9483B] text-white shadow-sm"
                >
                  LIVE
                </span>
              )}
              <h2 className="font-display text-[14.5px] font-bold text-hq-platinum truncate">
                {sessionTitle}
              </h2>
              {!isLinkedAgent && (
                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-hq-steel border border-hq-gunmetal/70 text-[10.5px] text-hq-platinum shrink-0">
                  <Link2Off className="w-3 h-3 text-hq-muted" />
                  <span>Unlinked session</span>
                </span>
              )}
            </div>
            <div className="mt-1 flex flex-wrap items-center gap-2 text-[11px] font-mono text-hq-muted">
              <span className="select-all truncate">{activeSession.id}</span>
              <span aria-hidden="true">·</span>
              <span>{activeSession.sessionMeta.branch}</span>
              <span aria-hidden="true">·</span>
              <span>Last activity: {activeSession.lastActivityAt}</span>
            </div>
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <span
              className={`hidden sm:inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full border text-[11px] font-mono ${
                activeSession.status === 'needs-you'
                  ? 'bg-[#2A2213] border-hq-gold-warm/80 text-hq-gold-primary'
                  : activeSession.status === 'live'
                  ? 'bg-[#0D221A] border-hq-green/45 text-hq-green'
                  : activeSession.status === 'disconnected'
                  ? 'bg-[#261216] border-hq-red/45 text-hq-red'
                  : activeSession.status === 'queued'
                  ? 'bg-transparent border-dashed border-hq-muted text-hq-platinum'
                  : 'bg-[#122232] border-hq-gunmetal/65 text-hq-platinum'
              }`}
            >
              {activeSession.statusLabel ?? activeSession.status}
            </span>

            {activeSession.runtime?.queue && onStopSession && (
              <button
                type="button"
                onClick={() => onStopSession(activeSession.id)}
                disabled={actionBusy || !activeSession.runtime.queue.canCancel}
                title="Keluarkan instruksi ini dari antrean; belum ada proses yang dijalankan"
                className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-[#122232] hover:bg-hq-steel border border-hq-gunmetal/65 text-[11.5px] font-medium text-hq-platinum transition-colors cursor-pointer disabled:opacity-50"
              >
                <X className="w-3.5 h-3.5" />
                <span>Batalkan antrean</span>
              </button>
            )}

            {activeSession.runtime?.running && onStopSession && (
              <button
                type="button"
                onClick={() => onStopSession(activeSession.id)}
                disabled={actionBusy || activeSession.runtime.lifecycle?.canStop === false}
                aria-label="Stop"
                title={
                  activeSession.runtime.lifecycle?.canStop === false
                    ? 'Penghentian tidak tersedia pada keadaan runtime saat ini'
                    : 'Hentikan eksekusi (lewat Executor, pohon proses diverifikasi)'
                }
                className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-[#261216] hover:bg-[#341a1f] border border-hq-red/45 text-[11.5px] font-medium text-hq-red transition-colors cursor-pointer disabled:opacity-50"
              >
                <Square className="w-3.5 h-3.5" />
                <span>Stop</span>
              </button>
            )}

            <button
              type="button"
              onClick={onToggleInspector}
              aria-expanded={inspectorOpen}
              title={inspectorOpen ? 'Collapse Context Inspector' : 'Expand Context Inspector'}
              className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-[#122232] hover:bg-hq-steel border border-hq-gunmetal/65 text-[11.5px] font-medium text-hq-platinum transition-colors cursor-pointer"
            >
              {inspectorOpen ? (
                <>
                  <PanelRightClose className="w-3.5 h-3.5 text-hq-muted" />
                  <span className="hidden xl:inline">Hide Inspector</span>
                </>
              ) : (
                <>
                  <PanelRightOpen className="w-3.5 h-3.5 text-hq-gold-primary" />
                  <span>Context Inspector</span>
                </>
              )}
            </button>
          </div>
        </div>

        {/* Observed Activity Strip (grounded status only) */}
        {(activeSession.workingLabel || activeSession.lastActivitySummary) && (
          <div className="px-4 py-1.5 bg-hq-canvas border-b border-hq-gunmetal/45 flex items-center justify-between gap-2 text-[11.5px] shrink-0">
            <div className="flex items-center gap-2 min-w-0 text-hq-platinum">
              <Terminal className="w-3.5 h-3.5 text-hq-gold-primary shrink-0" />
              <span className="truncate">
                {activeSession.workingLabel ?? activeSession.lastActivitySummary}
              </span>
            </div>
            <span className="text-[10.5px] font-mono text-hq-muted uppercase shrink-0">
              {activeSession.roomId}
            </span>
          </div>
        )}

        {/* Readable Expanded Timeline */}
        <ConversationTimeline
          session={activeSession}
          currentUsername={currentUsername}
          attentionRequests={attentionRequests}
          workItems={workItems}
          highlightedRequestId={highlightedRequestId}
          scrollTrigger={scrollTrigger}
          wideLayout
          onViewEvidence={() => {
            if (!inspectorOpen) onToggleInspector();
            setContextTab('evidence');
          }}
          onPermissionDecision={onPermissionDecision}
          onUserInputReply={onUserInputReply}
          onResolveBlockedRequest={onResolveBlockedRequest}
          onWorkReviewDecision={onWorkReviewDecision}
        />

        <AttentionCards
          requests={attentionRequests}
          sessionId={activeSession.id}
          busy={actionBusy ?? false}
          onAction={onResolveBlockedRequest}
        />

        {activeSession.runtime && onReplyPermission && (
          <RuntimePermissionCards
            permissions={activeSession.runtime.pendingPermissions}
            busy={actionBusy}
            onReply={(requestId, decision) => onReplyPermission(activeSession.id, requestId, decision)}
          />
        )}

        {/* Message Composer */}
        <MessageComposer
          session={activeSession}
          wideLayout
          draft={draft}
          onDraftChange={onDraftChange}
          onSendMessage={onSendMessage}
        />
      </section>

      {/* Right Region: Collapsible Context Inspector */}
      {inspectorOpen && (
        <SessionContextInspector
          session={activeSession}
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

interface SessionContextInspectorProps extends Pick<RequestDecisionActions, 'onWorkReviewDecision'> {
  session: AgentSession;
  currentUsername: string;
  contextTab: ContextInspectorTab;
  onChangeContextTab: (tab: ContextInspectorTab) => void;
  attentionRequests: AttentionRequest[];
  workItems: WorkItem[];
  evidenceRecords: EvidenceRecord[];
  tasks: TaskItem[];
  highlightedRequestId: string | null;
  onClose: () => void;
  onFocusRequestInSession: (req: AttentionRequest) => void;
}

export function SessionContextInspector({
  session,
  currentUsername,
  contextTab,
  onChangeContextTab,
  attentionRequests,
  workItems,
  evidenceRecords,
  tasks,
  highlightedRequestId,
  onClose,
  onFocusRequestInSession,
  onWorkReviewDecision,
}: SessionContextInspectorProps) {
  const isLinkedAgent = Boolean(session.runtime || (session.agentId && session.agentName));
  const sessionAttention = attentionRequests.filter((r) => r.sessionId === session.id);
  const unresolvedSessionAttention = getUnresolvedRequests(sessionAttention);
  const sessionWorkItems = workItems.filter((w) => w.sessionId === session.id);
  const sessionEvidence = evidenceRecords.filter(
    (ev) =>
      sessionWorkItems.some((w) => w.id === ev.workItemId) || ev.workItemId === 'live-wi-none'
  );
  const linkedTasks = tasks.filter((t) =>
    session.agentName ? t.assignee.startsWith(session.agentName) : false
  );
  const observedToolHistory = session.timeline.flatMap((item) =>
    item.kind === 'agent_message' && item.activities ? item.activities : []
  );

  const contextTabs: { id: ContextInspectorTab; label: string; icon: React.ReactNode }[] = [
    { id: 'overview', label: 'Overview', icon: <LayoutList className="w-3.5 h-3.5" /> },
    { id: 'work', label: 'Work', icon: <Briefcase className="w-3.5 h-3.5" /> },
    { id: 'files', label: 'Files', icon: <GitBranch className="w-3.5 h-3.5" /> },
    { id: 'evidence', label: 'Evidence', icon: <ShieldCheck className="w-3.5 h-3.5" /> },
    { id: 'session', label: 'Session', icon: <UserCheck className="w-3.5 h-3.5" /> },
  ];

  return (
    <aside className="w-full md:w-[320px] xl:w-[356px] bg-[#0B1622] border-t md:border-t-0 md:border-l border-hq-gunmetal/55 flex flex-col shrink-0 min-h-0 max-h-[340px] md:max-h-none">
      <div className="px-3.5 py-3 border-b border-hq-gunmetal/45 hq-surface-header flex items-center justify-between gap-2 shrink-0">
        <div className="min-w-0">
          <div className="font-display text-[12.5px] font-bold uppercase tracking-[0.06em] text-hq-platinum truncate">
            Context Inspector
          </div>
          <div className="text-[11px] font-mono text-hq-muted truncate">
            {isLinkedAgent ? session.agentName : `Session ${session.id.slice(0, 8)}`}
          </div>
        </div>
        <button
          type="button"
          onClick={onClose}
          aria-label="Collapse Context Inspector"
          className="p-1.5 rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel transition-colors cursor-pointer"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* Inspector Tabs */}
      <div className="px-2.5 bg-hq-deep border-b border-hq-gunmetal/45 flex items-center gap-0.5 overflow-x-auto shrink-0">
        {contextTabs.map((tab) => {
          const active = contextTab === tab.id;
          return (
            <button
              key={tab.id}
              type="button"
              onClick={() => onChangeContextTab(tab.id)}
              className={`flex items-center gap-1.5 px-2.5 py-2.5 text-[11.5px] font-medium whitespace-nowrap border-b-2 transition-colors cursor-pointer ${
                active
                  ? 'border-hq-gold-primary text-hq-gold-primary font-semibold'
                  : 'border-transparent text-hq-muted hover:text-hq-platinum'
              }`}
            >
              {tab.icon}
              <span className="font-display">{tab.label}</span>
            </button>
          );
        })}
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto p-3.5 space-y-4">
        {contextTab === 'overview' ? (
          <>
            {/* Agent vs Session Identity Block */}
            <div className="rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 p-3 space-y-2">
              <div className="flex items-center justify-between">
                <span className="font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted">
                  Identity & Scope
                </span>
                <span className="text-[10.5px] font-mono text-hq-muted">
                  {session.runtimeProvider}
                </span>
              </div>
              <div className="flex items-center gap-2 text-[12.5px] font-semibold text-hq-platinum">
                {isLinkedAgent ? (
                  <>
                    <Bot className="w-4 h-4 text-hq-gold-primary shrink-0" />
                    <span>
                      Agent: {session.agentName} ({session.project})
                    </span>
                  </>
                ) : (
                  <>
                    <Link2Off className="w-4 h-4 text-hq-muted shrink-0" />
                    <span>Unlinked runtime session</span>
                  </>
                )}
              </div>
              <div className="text-[11px] font-mono text-hq-muted space-y-0.5">
                <div className="truncate">Session: {session.id}</div>
                {session.runtime && (
                  <>
                    <div className="truncate select-all">
                      Native OpenCode: {session.runtime.nativeSessionId ?? 'belum teramati'}
                    </div>
                    <div className="truncate">Model: {session.runtime.model ?? 'UNVERIFIED'}</div>
                    <div className="truncate select-all">
                      Attempt: {session.runtime.latestAttemptId ?? '—'} ({session.runtime.latestPhase ?? '—'})
                    </div>
                  </>
                )}
                <div>
                  Branch: <span className="text-hq-platinum">{session.sessionMeta.branch}</span>
                </div>
              </div>
            </div>

            {session.runtime && <ContinuityPanel sessionId={session.id} />}

            {/* Unresolved Attention Items for This Session */}
            <div className="space-y-2">
              <div className="flex items-center justify-between font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted">
                <span>Session Attention ({unresolvedSessionAttention.length})</span>
              </div>
              {unresolvedSessionAttention.length === 0 ? (
                <div className="p-3 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] text-hq-muted">
                  No pending attention requests in this session.
                </div>
              ) : (
                <div className="space-y-2">
                  {unresolvedSessionAttention.map((req) => {
                    const typeMeta = getRequestTypeMeta(req.type);
                    return (
                      <button
                        key={req.id}
                        type="button"
                        onClick={() => onFocusRequestInSession(req)}
                        className="w-full text-left p-2.5 rounded-lg bg-[#122232] hover:bg-hq-steel border border-hq-gunmetal/65 transition-colors space-y-1 cursor-pointer"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="flex items-center gap-1.5 text-[11.5px] font-semibold text-hq-platinum">
                            {typeMeta.icon}
                            <span>{typeMeta.label}</span>
                          </span>
                          <ArrowUpRight className="w-3.5 h-3.5 text-hq-muted" />
                        </div>
                        <p className="text-[11.5px] text-hq-platinum/85 truncate">{req.description}</p>
                        <div className="flex items-center justify-between pt-0.5">
                          <RequestStatusIndicator status={req.status} />
                          <span className="text-[10.5px] font-mono text-hq-muted">
                            {req.timestamp}
                          </span>
                        </div>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Linked WorkItems & Tasks */}
            <div className="space-y-2">
              <div className="font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted">
                Work & Tasks ({sessionWorkItems.length + linkedTasks.length})
              </div>
              {sessionWorkItems.length === 0 && linkedTasks.length === 0 ? (
                <div className="p-3 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] text-hq-muted">
                  No linked WorkItems or tasks for this session.
                </div>
              ) : (
                <div className="space-y-1.5">
                  {sessionWorkItems.map((wi) => (
                    <button
                      key={wi.id}
                      type="button"
                      onClick={() => onChangeContextTab('work')}
                      className="w-full text-left p-2.5 rounded-lg bg-[#0F1E2D] hover:bg-hq-steel border border-hq-gunmetal/55 space-y-1 cursor-pointer transition-colors"
                    >
                      <div className="flex items-center justify-between text-[11px] font-mono">
                        <span className="text-hq-gold-primary">
                          {wi.id} · {wi.revision}
                        </span>
                        <RequestStatusIndicator status={wi.reviewStatus} />
                      </div>
                      <div className="text-[12px] text-hq-platinum font-medium leading-snug">
                        {wi.title}
                      </div>
                    </button>
                  ))}
                  {linkedTasks.map((t) => (
                    <div
                      key={t.id}
                      className="p-2.5 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 space-y-1"
                    >
                      <div className="flex items-center justify-between text-[10.5px] font-mono text-hq-muted">
                        <span>{t.id}</span>
                        <span>{t.status}</span>
                      </div>
                      <div className="text-[12px] text-hq-platinum">{t.title}</div>
                    </div>
                  ))}
                </div>
              )}
            </div>

            {/* Observed Tool Action History */}
            <div className="space-y-2">
              <div className="font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted">
                Observed Tool History ({observedToolHistory.length})
              </div>
              {observedToolHistory.length === 0 ? (
                <div className="p-3 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] text-hq-muted">
                  No tool executions recorded yet.
                </div>
              ) : (
                <div className="rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 divide-y divide-hq-gunmetal/35">
                  {observedToolHistory.map((act) => (
                    <div
                      key={act.id}
                      className="px-3 py-2 flex items-center justify-between gap-2 text-[11.5px]"
                    >
                      <span className="flex items-center gap-2 text-hq-platinum truncate">
                        {act.status === 'done' ? (
                          <CheckCircle2 className="w-3.5 h-3.5 text-hq-green shrink-0" />
                        ) : (
                          <Clock className="w-3.5 h-3.5 text-hq-gold-primary shrink-0" />
                        )}
                        <span className="truncate">{act.title}</span>
                      </span>
                      <span className="font-mono text-[10.5px] text-hq-muted shrink-0">
                        {act.duration}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </>
        ) : (
          <SessionContextContent
            tab={contextTab}
            session={session}
            currentUsername={currentUsername}
            sessionWorkItems={sessionWorkItems}
            sessionEvidence={sessionEvidence}
            highlightedRequestId={highlightedRequestId}
            onViewEvidence={() => onChangeContextTab('evidence')}
            onWorkReviewDecision={onWorkReviewDecision}
          />
        )}
      </div>
    </aside>
  );
}
