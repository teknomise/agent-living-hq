import { useState, useEffect, useRef, useLayoutEffect } from 'react';
import {
  Terminal,
  ChevronUp,
  ChevronDown,
  FileText,
  Search,
  FlaskConical,
  CheckCircle2,
  Paperclip,
  AtSign,
  Send,
  Shield,
  Clock,
  AlertCircle,
  CheckCheck,
} from 'lucide-react';
import {
  AgentSession,
  AttentionRequest,
  ConversationTimelineItem,
  EvidenceRecord,
  MessageDeliveryStatus,
  RequestDecisionActions,
  SessionDraftState,
  ToolActivity,
  WorkItem,
} from '../types/agentHq';
import {
  InlinePermissionRequest,
  InlineUserInputRequest,
  InlineBlockedExecution,
  InlineWorkApproval,
  RequestResolutionRecord,
} from './InlineRequestCards';

function renderInlineTokens(text: string): React.ReactNode[] {
  const parts = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return parts.map((part, idx) => {
    if (part.startsWith('`') && part.endsWith('`') && part.length >= 2) {
      return (
        <code
          key={idx}
          className="px-1.5 py-0.5 mx-0.5 rounded bg-[#07101A] border border-hq-gunmetal/55 text-hq-cyan font-mono text-[11.5px]"
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    if (part.startsWith('**') && part.endsWith('**') && part.length >= 4) {
      return (
        <strong key={idx} className="font-semibold text-hq-platinum">
          {part.slice(2, -2)}
        </strong>
      );
    }
    return <span key={idx}>{part}</span>;
  });
}

function FormattedMessageContent({ text }: { text: string }) {
  const blocks = text.split(/(```[\s\S]*?```)/g);

  return (
    <div className="space-y-2 text-[13px] leading-relaxed text-hq-platinum">
      {blocks.map((block, bIdx) => {
        if (!block) return null;
        if (block.startsWith('```') && block.endsWith('```') && block.length >= 6) {
          const inner = block.slice(3, -3).replace(/^\n/, '');
          const firstNewline = inner.indexOf('\n');
          const hasLang =
            firstNewline > 0 && /^[a-zA-Z0-9_-]{1,16}$/.test(inner.slice(0, firstNewline).trim());
          const lang = hasLang ? inner.slice(0, firstNewline).trim() : null;
          const codeBody = hasLang ? inner.slice(firstNewline + 1) : inner;

          return (
            <div
              key={bIdx}
              className="rounded-lg hq-surface-recessed border border-hq-gunmetal/65 overflow-hidden my-1.5"
            >
              {lang && (
                <div className="px-3 py-1 border-b border-hq-gunmetal/45 bg-hq-canvas text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                  {lang}
                </div>
              )}
              <pre className="p-2.5 overflow-x-auto text-[11.5px] font-mono text-hq-platinum leading-relaxed">
                <code>{codeBody}</code>
              </pre>
            </div>
          );
        }

        const lines = block.split('\n');
        return (
          <div key={bIdx} className="space-y-1">
            {lines.map((line, lIdx) => {
              const trimmed = line.trim();
              if (!trimmed) return null;
              if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
                return (
                  <div key={lIdx} className="flex items-start gap-2 pl-1">
                    <span className="text-hq-gold-warm mt-1.5 w-1.5 h-1.5 rounded-full bg-hq-gold-warm shrink-0" />
                    <span>{renderInlineTokens(trimmed.slice(2))}</span>
                  </div>
                );
              }
              return <p key={lIdx}>{renderInlineTokens(line)}</p>;
            })}
          </div>
        );
      })}
    </div>
  );
}

function DeliveryStatusBadge({ status }: { status?: MessageDeliveryStatus }) {
  if (!status) return null;
  switch (status) {
    case 'delivered':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-green">
          <CheckCheck className="w-3 h-3" />
          <span>Delivered</span>
        </span>
      );
    case 'sending':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-cyan">
          <Clock className="w-3 h-3" />
          <span>Sending</span>
        </span>
      );
    case 'queued':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-gold-primary">
          <Clock className="w-3 h-3" />
          <span>Queued</span>
        </span>
      );
    case 'uncertain':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-gold-primary">
          <AlertCircle className="w-3 h-3" />
          <span>Delivery uncertain</span>
        </span>
      );
    case 'failed':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-red">
          <AlertCircle className="w-3 h-3" />
          <span>Failed</span>
        </span>
      );
  }
}

function renderToolIcon(icon: 'doc' | 'search' | 'flask' | 'terminal' | 'shield') {
  switch (icon) {
    case 'doc':
      return <FileText className="w-3.5 h-3.5 text-hq-muted shrink-0" />;
    case 'search':
      return <Search className="w-3.5 h-3.5 text-hq-muted shrink-0" />;
    case 'flask':
      return <FlaskConical className="w-3.5 h-3.5 text-hq-muted shrink-0" />;
    case 'shield':
      return <Shield className="w-3.5 h-3.5 text-hq-muted shrink-0" />;
    default:
      return <Terminal className="w-3.5 h-3.5 text-hq-muted shrink-0" />;
  }
}

interface ConversationTimelineProps extends RequestDecisionActions {
  session: AgentSession;
  currentUsername: string;
  attentionRequests: AttentionRequest[];
  workItems: WorkItem[];
  highlightedRequestId: string | null;
  scrollTrigger: number;
  wideLayout?: boolean;
  compact?: boolean;
  onViewEvidence: () => void;
}

interface UserMessageViewProps {
  item: Extract<ConversationTimelineItem, { kind: 'user_message' }>;
}

function UserMessageView({ item }: UserMessageViewProps) {
  return (
    <div className="space-y-2">
      {item.timestamp && (
        <div className="text-center text-[11px] font-mono text-hq-muted">
          {item.timestamp}
        </div>
      )}
      <div className="ml-auto max-w-[88%] rounded-xl bg-gradient-to-b from-[#1E3346] to-[#172838] border border-hq-gunmetal/75 px-3.5 py-2.5 shadow-[inset_0_1px_0_rgba(213,223,229,0.08)]">
        <div className="flex items-center justify-between gap-3 mb-1">
          <span className="text-[11px] font-medium text-hq-muted">
            {item.authorName}
          </span>
          <DeliveryStatusBadge status={item.deliveryStatus} />
        </div>
        <FormattedMessageContent text={item.text} />
      </div>
    </div>
  );
}

interface ToolActivityPanelProps {
  activities: ToolActivity[];
  isExpanded: boolean;
  onToggleExpanded: () => void;
  selectedActivityId: string | null;
  onSelectActivity: (activityId: string | null) => void;
}

function ToolActivityPanel({
  activities,
  isExpanded,
  onToggleExpanded,
  selectedActivityId,
  onSelectActivity,
}: ToolActivityPanelProps) {
  return (
    <div className="rounded-xl hq-surface-recessed border border-hq-gunmetal/60 overflow-hidden">
      <button
        type="button"
        onClick={onToggleExpanded}
        aria-expanded={isExpanded}
        className="w-full px-3 py-2 flex items-center justify-between text-[12px] font-medium text-hq-platinum hover:bg-hq-steel/50 transition-colors cursor-pointer"
      >
        <span className="flex items-center gap-2">
          <Terminal className="w-3.5 h-3.5 text-hq-muted" />
          <span>
            {activities.length} tool activities{' '}
            <span className="text-hq-muted font-normal">
              ({activities.every((a) => a.status === 'done') ? 'completed' : 'in progress'})
            </span>
          </span>
        </span>
        <span className="flex items-center gap-1.5">
          <CheckCircle2 className="w-3.5 h-3.5 text-hq-green" />
          {isExpanded ? (
            <ChevronUp className="w-4 h-4 text-hq-muted" />
          ) : (
            <ChevronDown className="w-4 h-4 text-hq-muted" />
          )}
        </span>
      </button>

      {isExpanded && (
        <div className="border-t border-hq-gunmetal/45 divide-y divide-hq-gunmetal/30">
          {activities.map((act) => {
            const isSelected = selectedActivityId === act.id;
            return (
              <div key={act.id}>
                <button
                  type="button"
                  onClick={() => onSelectActivity(isSelected ? null : act.id)}
                  className="w-full px-3 py-2 flex items-center justify-between gap-2 text-left hover:bg-hq-steel/40 transition-colors cursor-pointer"
                >
                  <span className="flex items-center gap-2.5 text-[12px] text-hq-platinum truncate">
                    {renderToolIcon(act.icon)}
                    <span className="truncate">{act.title}</span>
                  </span>
                  <CheckCircle2 className="w-4 h-4 text-hq-green shrink-0" />
                </button>
                {isSelected && (
                  <div className="px-3 pb-2 pt-0.5 text-[11px] font-mono text-hq-muted bg-[#060E18]">
                    {act.detail} ({act.duration})
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

interface AgentMessageViewProps {
  item: Extract<ConversationTimelineItem, { kind: 'agent_message' }>;
  isExpanded: boolean;
  onToggleExpanded: () => void;
  selectedActivityId: string | null;
  onSelectActivity: (activityId: string | null) => void;
}

function AgentMessageView({
  item,
  isExpanded,
  onToggleExpanded,
  selectedActivityId,
  onSelectActivity,
}: AgentMessageViewProps) {
  return (
    <div className="flex items-start gap-2.5">
      <div className="w-7 h-7 rounded-lg bg-gradient-to-b from-[#2A2213] to-[#1A150B] border border-hq-gold-warm/70 flex items-center justify-center shrink-0 mt-0.5 shadow-[inset_0_1px_0_rgba(255,200,61,0.16)]">
        <svg
          viewBox="0 0 24 24"
          className="w-4 h-4 text-hq-gold-primary"
          stroke="currentColor"
          strokeWidth="1.8"
        >
          <line x1="12" y1="3" x2="12" y2="21" />
          <line x1="3" y1="12" x2="21" y2="12" />
          <line x1="5.6" y1="5.6" x2="18.4" y2="18.4" />
          <line x1="18.4" y1="5.6" x2="5.6" y2="18.4" />
          <line x1="8.5" y1="3.7" x2="15.5" y2="20.3" />
          <line x1="20.3" y1="8.5" x2="3.7" y2="15.5" />
        </svg>
      </div>
      <div className="min-w-0 flex-1 space-y-2.5">
        <div className="font-display text-[12.5px] font-semibold text-hq-gold-warm">
          {item.authorName}
        </div>
        <FormattedMessageContent text={item.text} />

        {item.followUpText && <FormattedMessageContent text={item.followUpText} />}

        {item.activities && item.activities.length > 0 && (
          <ToolActivityPanel
            activities={item.activities}
            isExpanded={isExpanded}
            onToggleExpanded={onToggleExpanded}
            selectedActivityId={selectedActivityId}
            onSelectActivity={onSelectActivity}
          />
        )}
      </div>
    </div>
  );
}

/** Scroll position by session id, for as long as the page is open. */
const scrolledTo = new Map<string, number>();

export function ConversationTimeline({
  session,
  currentUsername,
  attentionRequests,
  workItems,
  highlightedRequestId,
  scrollTrigger,
  wideLayout = false,
  compact = false,
  onViewEvidence,
  onPermissionDecision,
  onUserInputReply,
  onResolveBlockedRequest,
  onWorkReviewDecision,
}: ConversationTimelineProps) {
  const [expandedActivities, setExpandedActivities] = useState<Record<string, boolean>>({
    'tl-agent-1': false,
    'live-tl-2': false,
  });
  const [selectedActivityId, setSelectedActivityId] = useState<string | null>(null);
  const scrollContainerRef = useRef<HTMLDivElement>(null);

  // Where each conversation was left, so that another mode shows the same place (E05.02).
  const filled = session.timeline.length > 0;
  useLayoutEffect(() => {
    const container = scrollContainerRef.current;
    if (container && filled) container.scrollTop = scrolledTo.get(session.id) ?? 0;
  }, [session.id, filled]);

  useEffect(() => {
    if (!highlightedRequestId) return;
    const rafId = requestAnimationFrame(() => {
      const container = scrollContainerRef.current;
      if (!container) return;
      const approval = session.timeline.find(
        (item) => item.kind === 'work_approval' && item.requestId === highlightedRequestId
      );
      const candidateIds = [
        `timeline-req-${highlightedRequestId}`,
        `timeline-work-${highlightedRequestId}`,
        ...(approval?.kind === 'work_approval'
          ? [`timeline-work-${approval.workItemId}`]
          : []),
      ];
      let target: Element | null = null;
      for (const id of candidateIds) {
        target = container.querySelector(`#${CSS.escape(id)}`);
        if (target) break;
      }
      if (target instanceof HTMLElement) {
        // Scroll only this timeline container so nested page scroll regions stay put.
        const containerRect = container.getBoundingClientRect();
        const targetRect = target.getBoundingClientRect();
        const targetTop = targetRect.top - containerRect.top + container.scrollTop;
        const centered =
          target.offsetHeight > container.clientHeight - 24
            ? targetTop - 8
            : targetTop - (container.clientHeight - target.offsetHeight) / 2;
        container.scrollTo({ top: Math.max(0, centered), behavior: 'smooth' });
      }
    });
    return () => cancelAnimationFrame(rafId);
  }, [highlightedRequestId, scrollTrigger, session.id]);

  return (
    <div
      ref={scrollContainerRef}
      onScroll={(e) => {
        if (filled) scrolledTo.set(session.id, e.currentTarget.scrollTop);
      }}
      className={`flex-1 min-h-0 overflow-y-auto ${compact ? 'px-3 py-2.5' : 'px-4 py-3.5'}`}
    >
      <div className={`${wideLayout ? 'max-w-3xl mx-auto' : ''} ${compact ? 'space-y-2.5' : 'space-y-3.5'}`}>
        {session.transcriptUnavailable && (
          <div className="rounded-lg bg-[#122232] border border-hq-gunmetal/70 px-3 py-2.5 flex items-start gap-2 text-[11.5px] text-hq-platinum">
            <AlertCircle className="w-4 h-4 text-hq-gold-primary shrink-0 mt-0.5" />
            <div>
              <div className="font-semibold text-hq-platinum">Transcript unavailable</div>
              <p className="text-hq-muted mt-0.5">
                {session.transcriptUnavailableReason ??
                  'This runtime session is observable, but its message transcript stream is currently unavailable.'}
              </p>
            </div>
          </div>
        )}
        {session.timeline.length === 0 ? (
          <div className="py-10 text-center text-[12.5px] text-hq-muted">
            {session.transcriptUnavailable
              ? 'No readable transcript messages are available for this session.'
              : 'No observed conversation events in this session yet.'}
          </div>
        ) : (
          session.timeline.map((item) => {
            if (item.kind === 'user_message') {
              return <UserMessageView key={item.id} item={item} />;
            }

            if (item.kind === 'agent_message') {
              const isExpanded = expandedActivities[item.id] ?? true;
              return (
                <AgentMessageView
                  key={item.id}
                  item={item}
                  isExpanded={isExpanded}
                  onToggleExpanded={() =>
                    setExpandedActivities((prev) => ({
                      ...prev,
                      [item.id]: !isExpanded,
                    }))
                  }
                  selectedActivityId={selectedActivityId}
                  onSelectActivity={setSelectedActivityId}
                />
              );
            }

            if (item.kind === 'permission_request') {
              const req = attentionRequests.find(
                (r) => r.id === item.requestId && r.sessionId === session.id
              );
              if (!req) return null;
              return (
                <InlinePermissionRequest
                  key={item.id}
                  request={req}
                  highlighted={highlightedRequestId === req.id}
                  onDecision={onPermissionDecision}
                />
              );
            }

            if (item.kind === 'user_input_request') {
              const req = attentionRequests.find(
                (r) => r.id === item.requestId && r.sessionId === session.id
              );
              if (!req) return null;
              return (
                <InlineUserInputRequest
                  key={item.id}
                  request={req}
                  highlighted={highlightedRequestId === req.id}
                  onReply={onUserInputReply}
                />
              );
            }

            if (item.kind === 'blocked_execution') {
              const req = attentionRequests.find(
                (r) => r.id === item.requestId && r.sessionId === session.id
              );
              if (!req) return null;
              return (
                <InlineBlockedExecution
                  key={item.id}
                  request={req}
                  highlighted={highlightedRequestId === req.id}
                  onResolve={onResolveBlockedRequest}
                />
              );
            }

            if (item.kind === 'work_approval') {
              const wi = workItems.find(
                (w) => w.id === item.workItemId && w.sessionId === session.id
              );
              if (!wi) return null;
              return (
                <InlineWorkApproval
                  key={item.id}
                  workItem={wi}
                  currentUsername={currentUsername}
                  highlighted={
                    highlightedRequestId === item.requestId || highlightedRequestId === wi.id
                  }
                  onViewEvidence={onViewEvidence}
                  onReviewDecision={onWorkReviewDecision}
                />
              );
            }

            if (item.kind === 'resolution_record') {
              return (
                <RequestResolutionRecord
                  key={item.id}
                  requestTitle={item.requestTitle}
                  decision={item.decision}
                  actor={item.actor}
                  timestamp={item.timestamp}
                  note={item.note}
                />
              );
            }

            return null;
          })
        )}

        {/* Working Indicator */}
        {session.workingLabel &&
          session.status !== 'historical' &&
          session.status !== 'disconnected' && (
            <div className="flex items-center gap-2.5 pt-1 text-[12px] text-hq-platinum">
              {session.status === 'queued' ? (
                <Clock className="w-3.5 h-3.5 text-hq-muted shrink-0" />
              ) : (
                <span className="w-3.5 h-3.5 rounded-full border-2 border-hq-gold-primary/25 border-t-hq-gold-primary animate-spin-slow shrink-0" />
              )}
              <span>{session.workingLabel}</span>
            </div>
          )}
      </div>
    </div>
  );
}

interface MessageComposerProps {
  session: AgentSession;
  wideLayout?: boolean;
  compact?: boolean;
  draft?: SessionDraftState;
  onDraftChange?: (sessionId: string, next: SessionDraftState) => void;
  onSendMessage: (sessionId: string, text: string) => void;
}

export function MessageComposer({
  session,
  wideLayout = false,
  compact = false,
  draft,
  onDraftChange,
  onSendMessage,
}: MessageComposerProps) {
  const [localDraft, setLocalDraft] = useState<SessionDraftState>({
    text: '',
    attachedFile: null,
  });

  const activeDraft = draft ?? localDraft;
  const setActiveDraft = (next: SessionDraftState) => {
    if (onDraftChange) {
      onDraftChange(session.id, next);
    } else {
      setLocalDraft(next);
    }
  };

  const runtimeBlock = session.runtime
    ? session.runtime.queue
      ? 'Instruksi masih mengantre — instruksi berikutnya dapat dikirim setelah gilirannya selesai atau dibatalkan.'
      : session.runtime.running
      ? 'Eksekusi sedang berjalan — instruksi berikutnya dapat dikirim setelah selesai atau dihentikan.'
      : !session.runtime.canFollowUp
        ? 'Instruksi lanjutan belum tersedia: native session ID belum teramati dari runtime.'
        : null
    : null;
  const isReadOnly =
    session.status === 'historical' || session.status === 'disconnected' || runtimeBlock !== null;
  const canSend = Boolean(activeDraft.text.trim() || activeDraft.attachedFile);

  const handleSubmit = (e?: React.FormEvent) => {
    e?.preventDefault();
    if (isReadOnly || !canSend) return;
    const trimmed = activeDraft.text.trim();
    const payload = activeDraft.attachedFile
      ? `${trimmed ? trimmed + ' ' : ''}[Attached: ${activeDraft.attachedFile}]`
      : trimmed;
    onSendMessage(session.id, payload);
    setActiveDraft({ text: '', attachedFile: null });
  };

  return (
    <form onSubmit={handleSubmit} className={`${compact ? 'p-2.5 pt-1.5' : 'p-3.5 pt-2'} shrink-0`}>
      <div className={`${wideLayout ? 'max-w-3xl mx-auto' : ''}`}>
        <div
          className={`rounded-xl border ${compact ? 'p-2.5' : 'p-3'} transition-colors ${
            isReadOnly
              ? 'hq-surface-recessed border-hq-gunmetal/40 opacity-80'
              : 'hq-surface-recessed border-hq-gunmetal/70 focus-within:border-hq-gold-warm'
          }`}
        >
          {isReadOnly ? (
            <div className="py-1.5 px-1 text-[12px] text-hq-muted flex items-center justify-between gap-2">
              <span>
                {runtimeBlock ??
                  (session.status === 'historical'
                    ? 'Historical session transcript (read-only).'
                    : 'Session disconnected — reconnect session to send new messages.')}
              </span>
              <span className="font-mono text-[10.5px] uppercase text-hq-muted/75">
                {session.statusLabel ?? session.status}
              </span>
            </div>
          ) : (
            <>
              {activeDraft.attachedFile && (
                <div className="mb-2 inline-flex items-center gap-1.5 px-2 py-0.5 rounded bg-hq-steel border border-hq-gunmetal/75 text-[11px] font-mono text-hq-gold-primary">
                  <Paperclip className="w-3 h-3" />
                  <span>{activeDraft.attachedFile}</span>
                  <button
                    type="button"
                    onClick={() => setActiveDraft({ ...activeDraft, attachedFile: null })}
                    aria-label="Remove attachment"
                    className="text-hq-muted hover:text-white cursor-pointer"
                  >
                    ×
                  </button>
                </div>
              )}
              <textarea
                rows={compact ? 1 : 2}
                value={activeDraft.text}
                onChange={(e) => setActiveDraft({ ...activeDraft, text: e.target.value })}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault();
                    handleSubmit();
                  }
                }}
                placeholder={
                  session.agentName
                    ? `Message ${session.agentName} · ${session.project}...`
                    : `Message session ${session.id.slice(0, 8)}...`
                }
                className="w-full resize-none bg-transparent text-[13px] text-hq-platinum placeholder:text-hq-muted/60 focus:outline-none leading-relaxed"
              />

              <div className={`${compact ? 'mt-1.5' : 'mt-2'} flex items-center justify-between`}>
                <div className="flex items-center gap-1 text-hq-muted">
                  <button
                    type="button"
                    onClick={() =>
                      setActiveDraft({ ...activeDraft, attachedFile: 'sessionGuard.ts' })
                    }
                    aria-label="Attach file context"
                    title="Attach file context"
                    className="p-1.5 rounded-md hover:bg-hq-steel hover:text-hq-platinum transition-colors cursor-pointer"
                  >
                    <Paperclip className="w-4 h-4" />
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      setActiveDraft({ ...activeDraft, text: `${activeDraft.text}@auth ` })
                    }
                    aria-label="Mention module or agent"
                    title="Mention module or agent"
                    className="p-1.5 rounded-md hover:bg-hq-steel hover:text-hq-platinum transition-colors cursor-pointer"
                  >
                    <AtSign className="w-4 h-4" />
                  </button>
                </div>

                <button
                  type="submit"
                  disabled={!canSend}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-hq-gold-primary hover:bg-[#FFD466] disabled:bg-hq-steel disabled:text-hq-muted/70 disabled:border-hq-gunmetal/50 border border-[#FFE394]/60 active:scale-[0.98] text-hq-deep text-[12px] font-bold tracking-wide transition-all cursor-pointer disabled:cursor-not-allowed shadow-[0_2px_10px_rgba(255,200,61,0.18)] disabled:shadow-none"
                >
                  <Send className="w-3.5 h-3.5" />
                  <span className="font-display">Send</span>
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </form>
  );
}

interface SessionContextContentProps {
  tab: 'work' | 'files' | 'evidence' | 'session';
  session: AgentSession;
  currentUsername: string;
  sessionWorkItems: WorkItem[];
  sessionEvidence: EvidenceRecord[];
  highlightedRequestId: string | null;
  onViewEvidence: () => void;
  onWorkReviewDecision: (
    workItemId: string,
    decision: 'approved' | 'rejected' | 'changes_requested',
    note?: string
  ) => void;
}

export function SessionContextContent({
  tab,
  session,
  currentUsername,
  sessionWorkItems,
  sessionEvidence,
  highlightedRequestId,
  onViewEvidence,
  onWorkReviewDecision,
}: SessionContextContentProps) {
  if (tab === 'work') {
    return (
      <div className="space-y-3">
        <div className="font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted">
          Assigned WorkItems ({sessionWorkItems.length})
        </div>
        {sessionWorkItems.length === 0 ? (
          <div className="p-4 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] text-hq-muted text-center">
            No formal WorkItems assigned to this session.
          </div>
        ) : (
          sessionWorkItems.map((wi) => (
            <InlineWorkApproval
              key={wi.id}
              workItem={wi}
              currentUsername={currentUsername}
              highlighted={highlightedRequestId === wi.id}
              onViewEvidence={onViewEvidence}
              onReviewDecision={onWorkReviewDecision}
            />
          ))
        )}
      </div>
    );
  }

  if (tab === 'files') {
    return (
      <div className="space-y-2">
        <div className="font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted">
          Modified Files ({session.filesChanged.length})
        </div>
        {session.filesChanged.length === 0 ? (
          <div className="p-4 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] text-hq-muted text-center">
            No modified files recorded in this session.
          </div>
        ) : (
          session.filesChanged.map((file) => (
            <div
              key={file.path}
              className="p-2.5 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 flex items-center justify-between gap-2"
            >
              <span className="text-[12px] font-mono text-hq-platinum truncate">{file.path}</span>
              <span className="text-[11px] font-mono shrink-0 tabular-nums">
                <span className="text-hq-green">+{file.additions}</span>{' '}
                <span className="text-hq-red">-{file.deletions}</span>
              </span>
            </div>
          ))
        )}
      </div>
    );
  }

  if (tab === 'evidence') {
    return (
      <div className="space-y-2.5">
        <div className="font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted">
          Verification Runs ({sessionEvidence.length})
        </div>
        {sessionEvidence.length === 0 ? (
          <div className="p-4 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] text-hq-muted text-center">
            No evidence records linked to this session yet.
          </div>
        ) : (
          sessionEvidence.map((ev) => (
            <div
              key={ev.id}
              className="p-3 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 space-y-1.5"
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-[12.5px] font-semibold text-hq-platinum">{ev.label}</span>
                <CheckCircle2 className="w-4 h-4 text-hq-green shrink-0" />
              </div>
              <div className="flex items-center justify-between text-[11px] font-mono text-hq-muted">
                <span>
                  {ev.suite}
                  {ev.workItemId !== 'live-wi-none' ? ` · ${ev.workItemId}` : ''}
                </span>
                <span className="text-hq-green tabular-nums">
                  {ev.passed}/{ev.total} passed · {ev.time}
                </span>
              </div>
            </div>
          ))
        )}
      </div>
    );
  }

  return (
    <div className="space-y-2.5">
      <div className="font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted">
        Session Environment
      </div>
      <div className="rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 divide-y divide-hq-gunmetal/35">
        {[
          [
            'Linked Agent',
            session.agentName
              ? session.agentId
                ? `${session.agentName} (${session.agentId})`
                : session.agentName
              : 'Unlinked session',
          ],
          ...(session.runtime
            ? [
                ['Agent HQ session', session.runtime.hqSessionId],
                ['Native OpenCode session', session.runtime.nativeSessionId ?? 'belum teramati'],
                ['Latest attempt', session.runtime.latestAttemptId ?? '—'],
                ['Executor session', session.runtime.latestExecutorSessionId ?? '—'],
                ['Attempts', String(session.runtime.attemptCount)],
                ['Workspace', session.runtime.workspaceName],
                ['Runtime state (evidence)', session.statusLabel ?? session.status],
                ['Executor phase', session.runtime.latestPhase ?? '—'],
                ...(session.runtime.lifecycle
                  ? [
                      ['Runtime', session.runtime.lifecycle.runtime],
                      ['Executor', session.runtime.lifecycle.executor],
                      [
                        'Detak terakhir',
                        session.runtime.lifecycle.heartbeatMs
                          ? new Date(session.runtime.lifecycle.heartbeatMs).toLocaleTimeString()
                          : 'belum ada',
                      ],
                      ['Penghentian', session.runtime.lifecycle.termination],
                      ['Containment', session.runtime.lifecycle.containment],
                    ]
                  : []),
                ...session.runtime.resources,
                ['Provider', session.runtimeProvider],
                ['Model', session.runtime.model ?? 'UNVERIFIED'],
                ['Event cursor', String(session.runtime.eventCursor)],
                ['Tokens', session.sessionMeta.tokensUsed],
                ...(session.runtime.workContext
                  ? [
                      ['Tujuan', session.runtime.workContext.objective],
                      ['Lingkup', session.runtime.workContext.scope || '—'],
                      ['Kriteria selesai', session.runtime.workContext.acceptance || '—'],
                    ]
                  : []),
                [
                  'Bukti perubahan berkas',
                  session.runtime.evidence
                    ? [
                        ...session.runtime.evidence.added.map((f) => `+ ${f.path} (${f.sha256.slice(0, 12)})`),
                        ...session.runtime.evidence.modified.map((f) => `~ ${f.path} (${f.sha256.slice(0, 12)})`),
                        ...session.runtime.evidence.removed.map((p) => `- ${p}`),
                      ].join('; ') || 'tidak ada perubahan terukur'
                    : 'belum ada',
                ],
                ['Penerimaan', session.runtime.acceptanceLabel],
              ]
            : [
                ['Session ID', session.id.slice(0, 13) + '…'],
                ['Workspace', session.project],
                ['Observed Status', session.status],
                ['Provider', session.runtimeProvider],
                ['Engine', session.sessionMeta.model],
                ['Branch', session.sessionMeta.branch],
                ['Uptime', session.sessionMeta.uptime],
                ['Tokens', session.sessionMeta.tokensUsed],
                ['Sandbox', session.sessionMeta.sandbox],
              ]),
        ].map(([k, v]) => (
          <div key={k} className="px-3 py-2 flex items-center justify-between gap-2 text-[12px]">
            <span className="text-hq-muted shrink-0">{k}</span>
            <span className="font-mono text-hq-platinum truncate" title={v}>{v}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
