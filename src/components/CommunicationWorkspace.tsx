import { ContinuityPanel } from './ContinuityPanel';
import { SessionBadgeMark } from './SessionBadgeMark';
import { ControlDock, type DockHandlers } from './ControlDock';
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
  ArrowUpRight,
  CheckCircle2,
  Clock,
  SquareTerminal,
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
import { CommsSessionList } from './CommsSessionList';
import { CommsDetailPanel } from './CommsDetailPanel';
import {
  ConversationTimeline,
  MessageComposer,
  SessionContextContent,
} from './ConversationTimeline';
import { getRequestTypeMeta, RequestStatusIndicator } from './RequestStatusIndicator';
import { getUnresolvedRequests } from '../lib/attention';

export type ContextInspectorTab = 'overview' | 'work' | 'files' | 'evidence' | 'session';

interface CommunicationWorkspaceProps extends RequestDecisionActions {
  /** E05 batch 5.3: the terminal of the open session (read only). */
  onOpenTerminal?: (sessionId: string) => void;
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
  onSendMessage: (sessionId: string, text: string) => void | Promise<unknown>;
  /** Why the last instruction or decision was not taken, in the words of the server. */
  sendError?: string | null;
  /** E05.07: the commands of the control dock of a runtime session. */
  dock?: DockHandlers;
  /** An instruction to the open session is under way. */
  sending?: boolean;
  /** The session that was open is still being read: nothing else is shown in its place. */
  loading?: boolean;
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
  onOpenTerminal,
  highlightedRequestId,
  scrollTrigger,
  onSelectSession,
  onFocusRequestInSession,
  draft,
  onDraftChange,
  onSendMessage,
  sendError,
  dock,
  sending = false,
  newSession,
  loading = false,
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
          <CommsSessionList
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
  if (!activeSession && loading) {
    // The list stays, so another session can be chosen while this one is slow to come.
    return (
      <div className="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden bg-hq-deep">
        {sessions.length > 0 && navigatorOpen && (
          <CommsSessionList
            sessions={sessions}
            activeSessionId=""
            attentionRequests={attentionRequests}
            onSelectSession={onSelectSession}
            onCollapse={onToggleNavigator}
          />
        )}
        <div className="flex-1 flex items-center justify-center p-6">
          <p role="status" data-restoring className="text-sm text-hq-platinum/80">Memuat sesi…</p>
        </div>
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
    ? activeSession.agentName
    : `Sesi tanpa agen · ${activeSession.id.slice(0, 8)}`;
  const headerButton =
    'inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border text-[11.5px] font-medium cursor-pointer disabled:opacity-50';

  return (
    <div className="flex-1 min-h-0 flex overflow-hidden relative bg-hq-deep">
      {/* Left: the sessions. On a narrow screen it takes the whole width. */}
      {navigatorOpen && (
        <CommsSessionList
          sessions={sessions}
          activeSessionId={activeSession.id}
          attentionRequests={attentionRequests}
          onSelectSession={onSelectSession}
          onCollapse={onToggleNavigator}
        />
      )}

      {/* Center: the conversation, as wide as the rest allows. */}
      <section data-conversation-pane className={`flex-1 min-w-0 flex-col bg-hq-deep min-h-0 ${navigatorOpen ? 'hidden md:flex' : 'flex'}`}>
        <div className="px-3 md:px-4 py-2.5 border-b border-hq-gunmetal/55 hq-surface-header hq-brushed-overlay flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            {!navigatorOpen && (
              <button
                type="button"
                onClick={onToggleNavigator}
                aria-label="Buka daftar sesi"
                title="Buka daftar sesi"
                className="p-1.5 rounded-lg bg-[#122232] hover:bg-hq-steel border border-hq-gunmetal/65 text-hq-gold-warm cursor-pointer shrink-0"
              >
                <PanelLeftOpen className="w-4 h-4" />
              </button>
            )}
            <div className="min-w-0">
              <div className="flex items-center gap-2 min-w-0">
                {/* On a phone the status in the line below says it. */}
                <span className="hidden sm:contents">
                  <SessionBadgeMark badge={activeSession.stateBadge} />
                </span>
                <h2 className="font-display text-[14.5px] font-bold text-hq-platinum truncate">{sessionTitle}</h2>
                {!isLinkedAgent && <Link2Off aria-hidden="true" className="w-3.5 h-3.5 text-hq-muted shrink-0" />}
              </div>
              <div className="mt-0.5 flex items-center gap-1.5 text-[11px] font-mono text-hq-muted min-w-0">
                <span className="truncate">{activeSession.project}</span>
                <span aria-hidden="true">·</span>
                <span data-header-status className="text-hq-platinum whitespace-nowrap">
                  {activeSession.statusLabel ?? activeSession.status}
                </span>
                <span aria-hidden="true" className="hidden lg:inline">·</span>
                <span className="hidden lg:inline whitespace-nowrap">aktivitas terakhir {activeSession.lastActivityAt}</span>
              </div>
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            {activeSession.runtime && onOpenTerminal && (
              <button
                type="button"
                onClick={() => onOpenTerminal(activeSession.id)}
                aria-label="Buka Terminal"
                title="Buka Terminal"
                className={`${headerButton} bg-[#122232] hover:bg-hq-steel border-hq-gunmetal/65 text-hq-platinum`}
              >
                <SquareTerminal className="w-3.5 h-3.5 text-hq-muted" />
                <span className="hidden sm:inline">Terminal</span>
              </button>
            )}
            <button
              type="button"
              onClick={onToggleInspector}
              aria-expanded={inspectorOpen}
              aria-label="Detail sesi"
              title={inspectorOpen ? 'Tutup detail sesi' : 'Buka detail sesi'}
              className={`${headerButton} bg-[#122232] hover:bg-hq-steel border-hq-gunmetal/65 text-hq-platinum`}
            >
              {inspectorOpen ? <PanelRightClose className="w-3.5 h-3.5 text-hq-muted" /> : <PanelRightOpen className="w-3.5 h-3.5 text-hq-gold-primary" />}
              <span className="hidden sm:inline">Detail</span>
            </button>
          </div>
        </div>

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

        {/* What waits for a decision and what can be done now, always above the composer. */}
        {dock && (
          <ControlDock
            {...dock}
            session={activeSession}
            attentionRequests={attentionRequests}
            onDetails={() => {
              if (!inspectorOpen) onToggleInspector();
            }}
          />
        )}

        {sendError && (
          <div role="alert" className="mx-3.5 max-w-3xl md:w-full md:mx-auto rounded-lg border border-hq-red/55 bg-[#261216] px-3 py-2 text-[12px] text-hq-platinum">
            {sendError}
          </div>
        )}

        <MessageComposer
          session={activeSession}
          wideLayout
          draft={draft}
          onDraftChange={onDraftChange}
          onSendMessage={onSendMessage}
          sending={sending}
        />
      </section>

      {/* Right: details, opened when wanted. */}
      {inspectorOpen &&
        (activeSession.runtime ? (
          <CommsDetailPanel session={activeSession} onClose={onToggleInspector} />
        ) : (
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
        ))}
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

            {session.runtime && <ContinuityPanel sessionId={session.id} old={session.runtime?.control.data === 'Lama'} />}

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
