import { RuntimePermissionCards } from './RuntimePermissionCards';
import {
  ExternalLink,
  Move,
  X,
  MessageSquare,
  Briefcase,
  GitBranch,
  ShieldCheck,
  UserCheck,
} from 'lucide-react';
import { SessionBadgeMark } from './SessionBadgeMark';
import {
  AgentSession,
  AttentionRequest,
  EvidenceRecord,
  InspectorTab,
  RequestDecisionActions,
  SessionDraftState,
  WorkItem,
} from '../types/agentHq';
import {
  ConversationTimeline,
  MessageComposer,
  SessionContextContent,
} from './ConversationTimeline';

interface InspectorPanelProps extends RequestDecisionActions {
  session: AgentSession;
  currentUsername: string;
  activeTab: InspectorTab;
  onChangeTab: (tab: InspectorTab) => void;
  attentionRequests: AttentionRequest[];
  workItems: WorkItem[];
  evidenceRecords: EvidenceRecord[];
  onReplyPermission?: (sessionId: string, requestId: string, decision: 'once' | 'reject') => void;
  actionBusy?: boolean;
  highlightedRequestId: string | null;
  scrollTrigger: number;
  onClose: () => void;
  draft?: SessionDraftState;
  onDraftChange?: (sessionId: string, next: SessionDraftState) => void;
  onSendMessage: (sessionId: string, text: string) => void;
  expandedPopout: boolean;
  onTogglePopout: () => void;
}

export function InspectorPanel({
  session,
  currentUsername,
  activeTab,
  onChangeTab,
  attentionRequests,
  workItems,
  evidenceRecords,
  highlightedRequestId,
  scrollTrigger,
  onClose,
  draft,
  onDraftChange,
  onSendMessage,
  onPermissionDecision,
  onUserInputReply,
  onResolveBlockedRequest,
  onWorkReviewDecision,
  expandedPopout,
  onTogglePopout,
  onReplyPermission,
  actionBusy = false,
}: InspectorPanelProps) {
  const sessionWorkItems = workItems.filter((w) => w.sessionId === session.id);
  const sessionEvidence = evidenceRecords.filter(
    (ev) =>
      sessionWorkItems.some((w) => w.id === ev.workItemId) || ev.workItemId === 'live-wi-none'
  );

  const tabs: { id: InspectorTab; label: string; icon: React.ReactNode }[] = [
    { id: 'conversation', label: 'Conversation', icon: <MessageSquare className="w-3.5 h-3.5" /> },
    { id: 'work', label: 'Work', icon: <Briefcase className="w-3.5 h-3.5" /> },
    { id: 'files', label: 'Files', icon: <GitBranch className="w-3.5 h-3.5" /> },
    { id: 'evidence', label: 'Evidence', icon: <ShieldCheck className="w-3.5 h-3.5" /> },
    { id: 'session', label: 'Session', icon: <UserCheck className="w-3.5 h-3.5" /> },
  ];

  const isLinkedAgent = Boolean(session.runtime || (session.agentId && session.agentName));

  return (
    <aside
      className={`flex flex-col bg-hq-canvas border-t md:border-t-0 md:border-l border-hq-gunmetal/60 h-[52%] md:h-full shrink-0 transition-all duration-200 ${
        expandedPopout ? 'w-full md:w-[540px]' : 'w-full md:w-[360px] 2xl:w-[424px]'
      }`}
    >
      {/* Inspector Header */}
      <div className="px-4 pt-3.5 pb-2.5 hq-surface-header border-b border-hq-gunmetal/45 flex items-start justify-between gap-2 shrink-0">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <SessionBadgeMark badge={session.stateBadge} />
            <h2 className="font-display text-[15px] font-bold text-hq-platinum truncate">
              {isLinkedAgent ? (
                <>
                  {session.agentName} <span className="text-hq-muted font-normal">·</span>{' '}
                  {session.project}
                </>
              ) : (
                `Session ${session.id.slice(0, 8)} · ${session.project}`
              )}
            </h2>
          </div>
          <p className="mt-1 text-[11px] font-mono text-hq-muted truncate select-all">
            {session.id}
          </p>
        </div>

        <div className="flex items-center gap-1 text-hq-muted shrink-0">
          <button
            type="button"
            onClick={onTogglePopout}
            aria-label={expandedPopout ? 'Restore width' : 'Expand inspector'}
            title={expandedPopout ? 'Restore width' : 'Expand inspector'}
            className="p-1.5 rounded-md hover:bg-hq-elevated hover:text-hq-platinum transition-colors cursor-pointer"
          >
            <ExternalLink className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => onChangeTab('session')}
            aria-label="Session details"
            title="Session details"
            className="p-1.5 rounded-md hover:bg-hq-elevated hover:text-hq-platinum transition-colors cursor-pointer"
          >
            <Move className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close inspector"
            title="Close inspector"
            className="p-1.5 rounded-md hover:bg-hq-elevated hover:text-hq-platinum transition-colors cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Inspector Tabs */}
      <div className="px-2 bg-[#091420] border-b border-hq-gunmetal/55 flex items-center gap-1 overflow-x-auto shrink-0">
        {tabs.map((tab) => {
          const active = activeTab === tab.id;
          return (
            <button
              key={tab.id}
              type="button"
              onClick={() => onChangeTab(tab.id)}
              className={`flex items-center gap-1.5 px-2 py-2.5 text-[12px] font-medium whitespace-nowrap border-b-2 transition-colors cursor-pointer ${
                active
                  ? 'border-hq-gold-primary text-hq-gold-primary font-semibold'
                  : 'border-transparent text-hq-muted hover:text-hq-platinum'
              }`}
            >
              {/* Five tabs only fit the narrow panel without their icons. */}
              {expandedPopout && tab.icon}
              <span className="font-display">{tab.label}</span>
            </button>
          );
        })}
      </div>

      {/* Tab Body */}
      {activeTab === 'conversation' ? (
        <ConversationTimeline
          session={session}
          currentUsername={currentUsername}
          attentionRequests={attentionRequests}
          workItems={workItems}
          highlightedRequestId={highlightedRequestId}
          scrollTrigger={scrollTrigger}
          onViewEvidence={() => onChangeTab('evidence')}
          onPermissionDecision={onPermissionDecision}
          onUserInputReply={onUserInputReply}
          onResolveBlockedRequest={onResolveBlockedRequest}
          onWorkReviewDecision={onWorkReviewDecision}
        />
      ) : (
        <div className="flex-1 min-h-0 overflow-y-auto px-4 py-3.5">
          <SessionContextContent
            tab={activeTab}
            session={session}
            currentUsername={currentUsername}
            sessionWorkItems={sessionWorkItems}
            sessionEvidence={sessionEvidence}
            highlightedRequestId={highlightedRequestId}
            onViewEvidence={() => onChangeTab('evidence')}
            onWorkReviewDecision={onWorkReviewDecision}
          />
        </div>
      )}

      {onReplyPermission && session.runtime && (
        <RuntimePermissionCards
          permissions={session.runtime.pendingPermissions}
          busy={actionBusy}
          onReply={(requestId, decision) => onReplyPermission(session.id, requestId, decision)}
        />
      )}

      {/* Bottom Message Composer */}
      <MessageComposer
        session={session}
        draft={draft}
        onDraftChange={onDraftChange}
        onSendMessage={onSendMessage}
      />
    </aside>
  );
}
