import { useState, useEffect, useRef, useLayoutEffect } from 'react';
import {
  Terminal,
  ChevronUp,
  ChevronDown,
  FileText,
  Search,
  FlaskConical,
  CheckCircle2,
  Send,
  ShieldAlert,
  ShieldX,
  XCircle,
  HelpCircle,
  Loader2,
  MinusCircle,
  ArrowDown,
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
  TurnNotice,
  WorkItem,
} from '../types/agentHq';
import {
  InlinePermissionRequest,
  InlineUserInputRequest,
  InlineBlockedExecution,
  InlineWorkApproval,
  RequestResolutionRecord,
} from './InlineRequestCards';
import { Markdown } from './Markdown';
import { atBottom, sendsOnEnter } from '../lib/conversation';

function DeliveryStatusBadge({ status }: { status?: MessageDeliveryStatus }) {
  if (!status) return null;
  switch (status) {
    case 'delivered':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-green">
          <CheckCheck className="w-3 h-3" />
          <span>Terkirim</span>
        </span>
      );
    case 'sending':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-cyan">
          <Clock className="w-3 h-3" />
          <span>Mengirim</span>
        </span>
      );
    case 'queued':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-gold-primary">
          <Clock className="w-3 h-3" />
          <span>Antre</span>
        </span>
      );
    case 'uncertain':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-gold-primary">
          <AlertCircle className="w-3 h-3" />
          <span>Belum pasti terkirim</span>
        </span>
      );
    case 'failed':
      return (
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-hq-red">
          <AlertCircle className="w-3 h-3" />
          <span>Tidak terkirim</span>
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
    <div className="space-y-2" data-turn={item.turn}>
      {(item.turn || item.timestamp) && (
        <div className="flex items-center gap-2 pt-1 text-[11px] font-mono text-hq-muted">
          <span aria-hidden="true" className="h-px flex-1 bg-hq-gunmetal/55" />
          <span>{[item.turn ? `Instruksi ${item.turn}` : null, item.timestamp].filter(Boolean).join(' · ')}</span>
          <span aria-hidden="true" className="h-px flex-1 bg-hq-gunmetal/55" />
        </div>
      )}
      <div
        data-message="user"
        className="ml-auto w-fit max-w-[88%] min-w-[180px] rounded-xl bg-gradient-to-b from-[#1E3346] to-[#172838] border border-hq-gunmetal/75 px-3.5 py-2.5 shadow-[inset_0_1px_0_rgba(213,223,229,0.08)]"
      >
        <div className="flex items-center justify-between gap-3 mb-1">
          <span className="text-[11px] font-medium text-hq-muted">{item.authorName}</span>
          <DeliveryStatusBadge status={item.deliveryStatus} />
        </div>
        {/* What the user wrote, exactly. */}
        <div className="text-[13px] leading-relaxed text-hq-platinum whitespace-pre-wrap break-words">{item.text}</div>
      </div>
    </div>
  );
}

const TOOL_STATE: Record<ToolActivity['status'], { label: string; icon: typeof CheckCircle2; tone: string }> = {
  waiting: { label: 'menunggu izin', icon: ShieldAlert, tone: 'text-hq-gold-primary' },
  denied: { label: 'ditolak', icon: ShieldX, tone: 'text-hq-gold-primary' },
  failed: { label: 'gagal', icon: XCircle, tone: 'text-hq-red' },
  unknown: { label: 'belum pasti', icon: HelpCircle, tone: 'text-hq-gold-primary' },
  running: { label: 'berjalan', icon: Loader2, tone: 'text-hq-cyan' },
  pending: { label: 'menunggu', icon: Clock, tone: 'text-hq-muted' },
  interrupted: { label: 'tidak selesai', icon: MinusCircle, tone: 'text-hq-muted' },
  done: { label: 'selesai', icon: CheckCircle2, tone: 'text-hq-green' },
};

function ToolStateIcon({ status }: { status: ToolActivity['status'] }) {
  const { icon: Icon, tone } = TOOL_STATE[status];
  return <Icon aria-hidden="true" className={`w-3.5 h-3.5 shrink-0 ${tone} ${status === 'running' ? 'animate-spin motion-reduce:animate-none' : ''}`} />;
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
  // The header says the state that matters most; only "everything succeeded" gets the green check.
  const states = Object.keys(TOOL_STATE) as ToolActivity['status'][];
  const worst = states.find((state) => activities.some((a) => a.status === state)) ?? 'done';
  const summary =
    worst === 'done' ? 'selesai' : `${activities.filter((a) => a.status === worst).length} ${TOOL_STATE[worst].label}`;
  return (
    <div data-tools={worst} className="rounded-xl hq-surface-recessed border border-hq-gunmetal/60 overflow-hidden">
      <button
        type="button"
        onClick={onToggleExpanded}
        aria-expanded={isExpanded}
        className="w-full px-3 py-2 flex items-center justify-between gap-2 text-[12px] font-medium text-hq-platinum hover:bg-hq-steel/50 transition-colors cursor-pointer"
      >
        <span className="flex items-center gap-2 min-w-0">
          <Terminal className="w-3.5 h-3.5 text-hq-muted shrink-0" />
          <span className="truncate">
            {activities.length} aktivitas tool <span className="text-hq-muted font-normal">({summary})</span>
          </span>
        </span>
        <span className="flex items-center gap-1.5 shrink-0">
          <ToolStateIcon status={worst} />
          {isExpanded ? <ChevronUp className="w-4 h-4 text-hq-muted" /> : <ChevronDown className="w-4 h-4 text-hq-muted" />}
        </span>
      </button>

      {isExpanded && (
        <div className="border-t border-hq-gunmetal/45 divide-y divide-hq-gunmetal/30">
          {activities.map((act) => {
            const isSelected = selectedActivityId === act.id;
            return (
              <div key={act.id} data-tool-status={act.status}>
                <button
                  type="button"
                  onClick={() => onSelectActivity(isSelected ? null : act.id)}
                  aria-expanded={isSelected}
                  className="w-full px-3 py-2 flex items-center justify-between gap-2 text-left hover:bg-hq-steel/40 transition-colors cursor-pointer"
                >
                  <span className="flex items-center gap-2.5 text-[12px] text-hq-platinum min-w-0">
                    {renderToolIcon(act.icon)}
                    <span className="truncate">{act.title}</span>
                  </span>
                  <span className={`flex items-center gap-1.5 text-[10.5px] font-mono shrink-0 ${TOOL_STATE[act.status].tone}`}>
                    <span>{TOOL_STATE[act.status].label}</span>
                    <ToolStateIcon status={act.status} />
                  </span>
                </button>
                {isSelected && (
                  <div className="px-3 pb-2.5 pt-1 text-[11px] font-mono text-hq-muted bg-[#060E18] space-y-1">
                    <div className="break-all text-hq-platinum">{act.title}</div>
                    {act.duration !== '—' && <div>Lama: {act.duration}</div>}
                    <pre tabIndex={0} className="max-h-48 overflow-auto whitespace-pre-wrap break-words">
                      {act.output ?? 'Belum ada keluaran yang dilaporkan runtime.'}
                    </pre>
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

const NOTICE_TONE: Record<TurnNotice['tone'], string> = {
  error: 'border-hq-red/55 bg-[#261216]',
  warn: 'border-amber-500/60 bg-[#2A2212]',
  info: 'border-hq-gunmetal/70 bg-[#122232]',
};

function Notice({ notice }: { notice: TurnNotice }) {
  return (
    <div data-notice={notice.tone} className={`rounded-lg border px-3 py-2.5 flex items-start gap-2 text-[12.5px] text-hq-platinum ${NOTICE_TONE[notice.tone]}`}>
      <AlertCircle aria-hidden="true" className={`w-4 h-4 shrink-0 mt-0.5 ${notice.tone === 'error' ? 'text-hq-red' : 'text-hq-gold-primary'}`} />
      <div className="min-w-0 space-y-1">
        <div>{notice.title}</div>
        {notice.details?.map((detail) => (
          <div key={detail} className="text-[11.5px] font-mono text-hq-muted break-words">
            Pesan runtime: {detail}
          </div>
        ))}
      </div>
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
    <div data-message="agent" data-streaming={item.streaming || undefined} className="flex items-start gap-2.5">
      <div className="w-7 h-7 rounded-lg bg-gradient-to-b from-[#2A2213] to-[#1A150B] border border-hq-gold-warm/70 flex items-center justify-center shrink-0 mt-0.5 shadow-[inset_0_1px_0_rgba(255,200,61,0.16)]">
        <svg
          viewBox="0 0 24 24"
          aria-hidden="true"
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
        <div className="font-display text-[12.5px] font-semibold text-hq-gold-warm">{item.authorName}</div>
        {item.text && <Markdown text={item.text} />}

        {item.followUpText && <Markdown text={item.followUpText} />}

        {item.activities && item.activities.length > 0 && (
          <ToolActivityPanel
            activities={item.activities}
            isExpanded={isExpanded}
            onToggleExpanded={onToggleExpanded}
            selectedActivityId={selectedActivityId}
            onSelectActivity={onSelectActivity}
          />
        )}

        {item.notices?.map((notice) => <Notice key={notice.title} notice={notice} />)}

        {item.footer && <div className="text-[11px] font-mono text-hq-muted">{item.footer}</div>}
      </div>
    </div>
  );
}

/** Where each conversation was left, by session id, for as long as the page is open. */
const scrolledTo = new Map<string, { top: number; follow: boolean }>();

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

  // Where each conversation was left, so that another mode shows the same place (E05.02). A
  // conversation that was at its end stays at its end while new content arrives (E05 batch 3.1).
  const filled = session.timeline.length > 0;
  const follow = useRef(true);
  const seen = useRef('');
  const [news, setNews] = useState(false);
  const turns = session.timeline.filter((item) => item.kind === 'user_message').length;
  const signature = session.timeline
    .map((item) =>
      item.kind === 'agent_message'
        ? `${item.text.length}.${item.activities?.map((a) => a.status).join('')}.${item.notices?.length}`
        : item.id,
    )
    .join('|');
  const toEnd = () => {
    const container = scrollContainerRef.current;
    if (container) container.scrollTop = container.scrollHeight;
    follow.current = true;
    setNews(false);
  };
  useLayoutEffect(() => {
    const container = scrollContainerRef.current;
    if (!container || !filled) return;
    const kept = scrolledTo.get(session.id);
    follow.current = kept?.follow ?? true;
    seen.current = '';
    setNews(false);
    container.scrollTop = follow.current ? container.scrollHeight : kept!.top;
  }, [session.id, filled]);
  // An instruction of one's own is what one wants to see.
  const sent = useRef({ id: session.id, turns });
  useLayoutEffect(() => {
    if (sent.current.id === session.id && turns > sent.current.turns && sent.current.turns > 0) toEnd();
    sent.current = { id: session.id, turns };
  }, [session.id, turns]);
  useLayoutEffect(() => {
    if (!filled) return;
    if (follow.current) toEnd();
    else if (seen.current && seen.current !== signature) setNews(true);
    seen.current = signature;
  }, [signature, filled]);
  // A card that appears below, a keyboard that opens: the end stays in view.
  useEffect(() => {
    const container = scrollContainerRef.current;
    if (!container || typeof ResizeObserver === 'undefined') return;
    const watch = new ResizeObserver(() => {
      if (follow.current) container.scrollTop = container.scrollHeight;
    });
    watch.observe(container);
    return () => watch.disconnect();
  }, []);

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

  const lastAnswer = session.timeline[session.timeline.length - 1];
  const saidAlready =
    lastAnswer?.kind === 'agent_message' &&
    lastAnswer.notices?.some((n) => n.title === session.workingLabel?.replace(/^⚠️\s*/, ''));

  return (
    <div className="flex-1 min-h-0 flex flex-col relative">
    <div
      ref={scrollContainerRef}
      data-conversation
      role="log"
      aria-label="Percakapan"
      aria-live="off"
      tabIndex={0}
      onScroll={({ currentTarget }) => {
        if (!filled) return;
        follow.current = atBottom(currentTarget);
        scrolledTo.set(session.id, { top: currentTarget.scrollTop, follow: follow.current });
        if (follow.current) setNews(false);
      }}
      className={`flex-1 min-h-0 overflow-y-auto ${compact ? 'px-3 py-2.5' : 'px-4 py-3.5'}`}
    >
      <div className={`${wideLayout ? 'max-w-3xl mx-auto' : ''} ${compact ? 'space-y-2.5' : 'space-y-3.5'}`}>
        {session.transcriptUnavailable && (
          <div className="rounded-lg bg-[#122232] border border-hq-gunmetal/70 px-3 py-2.5 flex items-start gap-2 text-[11.5px] text-hq-platinum">
            <AlertCircle className="w-4 h-4 text-hq-gold-primary shrink-0 mt-0.5" />
            <div>
              <div className="font-semibold text-hq-platinum">Transkrip tidak tersedia</div>
              <p className="text-hq-muted mt-0.5">
                {session.transcriptUnavailableReason ??
                  'Sesi runtime ini terlihat, tetapi transkrip pesannya sedang tidak bisa diambil.'}
              </p>
            </div>
          </div>
        )}
        {session.timeline.length === 0 ? (
          <div className="py-10 text-center text-[12.5px] text-hq-muted">
            {session.transcriptUnavailable
              ? 'Tidak ada pesan transkrip yang bisa dibaca untuk sesi ini.'
              : 'Belum ada percakapan yang teramati di sesi ini.'}
          </div>
        ) : (
          session.timeline.map((item) => {
            if (item.kind === 'user_message') {
              return <UserMessageView key={item.id} item={item} />;
            }

            if (item.kind === 'agent_message') {
              // Open while something in it still needs a look; a finished one folds away.
              const isExpanded =
                expandedActivities[item.id] ?? Boolean(item.streaming || item.activities?.some((a) => a.status !== 'done'));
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
          !saidAlready &&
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
      {news && (
        <button
          type="button"
          onClick={toEnd}
          className="absolute bottom-2 left-1/2 -translate-x-1/2 inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-hq-gold-primary text-hq-deep text-[12px] font-bold shadow-lg cursor-pointer"
        >
          <ArrowDown className="w-3.5 h-3.5" />
          <span>Pesan baru</span>
        </button>
      )}
    </div>
  );
}

interface MessageComposerProps {
  session: AgentSession;
  wideLayout?: boolean;
  compact?: boolean;
  draft?: SessionDraftState;
  onDraftChange?: (sessionId: string, next: SessionDraftState) => void;
  /** A promise = the answer of the server is awaited, and the caller keeps the draft until then. */
  onSendMessage: (sessionId: string, text: string) => void | Promise<unknown>;
  /** An instruction to this session is under way, also one sent before this box was shown. */
  sending?: boolean;
}

export function MessageComposer({
  session,
  wideLayout = false,
  compact = false,
  draft,
  onDraftChange,
  onSendMessage,
  sending: underWay = false,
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

  const runtimeBlock = session.runtime?.sendBlock ?? null;
  const isReadOnly =
    session.status === 'historical' || session.status === 'disconnected' || runtimeBlock !== null;
  // One press, one instruction: nothing more leaves for this session until the answer is here.
  const inFlight = useRef(new Set<string>());
  const [, setSentCount] = useState(0);
  const sending = underWay || inFlight.current.has(session.id);
  const canSend = !sending && Boolean(activeDraft.text.trim());

  const handleSubmit = () => {
    const sessionId = session.id;
    if (isReadOnly || !canSend || underWay || inFlight.current.has(sessionId)) return;
    inFlight.current.add(sessionId);
    setSentCount((n) => n + 1);
    const answer = onSendMessage(sessionId, activeDraft.text.trim());
    const done = () => {
      inFlight.current.delete(sessionId);
      setSentCount((n) => n + 1);
    };
    // Without an answer to wait for (demo data) the field is emptied at once.
    if (answer) void answer.finally(done);
    else {
      setActiveDraft({ text: '', attachedFile: null });
      done();
    }
  };

  const lines = activeDraft.text.split('\n').length;

  return (
    <form
      onSubmit={(submitted) => {
        submitted.preventDefault();
        handleSubmit();
      }}
      className={`${compact ? 'p-2.5 pt-1.5' : 'p-3.5 pt-2'} shrink-0`}
    >
      <div className={`${wideLayout ? 'max-w-3xl mx-auto' : ''}`}>
        <div
          className={`rounded-xl border ${compact ? 'p-2.5' : 'p-3'} transition-colors ${
            isReadOnly
              ? 'hq-surface-recessed border-hq-gunmetal/40'
              : 'hq-surface-recessed border-hq-gunmetal/70 focus-within:border-hq-gold-warm'
          }`}
        >
          {isReadOnly ? (
            <div data-send-block className="py-1.5 px-1 text-[12px] space-y-1">
              <div className="text-hq-platinum/85">
                {runtimeBlock ??
                  (session.status === 'historical'
                    ? 'Riwayat sesi (hanya baca).'
                    : 'Sesi terputus — sambungkan lagi untuk mengirim pesan.')}
              </div>
              {activeDraft.text.trim() && <div className="truncate text-hq-muted">Draf tersimpan: {activeDraft.text}</div>}
            </div>
          ) : (
            <div className="flex items-end gap-2">
              <textarea
                rows={Math.min(8, Math.max(compact ? 1 : 2, lines))}
                value={activeDraft.text}
                onChange={({ target }) => setActiveDraft({ ...activeDraft, text: target.value })}
                onKeyDown={(pressed) => {
                  if (sendsOnEnter(pressed)) {
                    pressed.preventDefault();
                    handleSubmit();
                  }
                }}
                aria-label="Instruksi"
                title="Enter untuk mengirim, Shift+Enter untuk baris baru"
                placeholder={
                  session.agentName
                    ? `Instruksi untuk ${session.agentName}…`
                    : `Instruksi untuk sesi ${session.id.slice(0, 8)}…`
                }
                className="min-w-0 flex-1 resize-none bg-transparent text-[13px] text-hq-platinum placeholder:text-hq-muted/80 focus:outline-none leading-relaxed"
              />
              <button
                type="submit"
                disabled={!canSend}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-hq-gold-primary hover:bg-[#FFD466] disabled:bg-hq-steel disabled:text-hq-muted/70 disabled:border-hq-gunmetal/50 border border-[#FFE394]/60 active:scale-[0.98] text-hq-deep text-[12px] font-bold tracking-wide transition-all cursor-pointer disabled:cursor-not-allowed shadow-[0_2px_10px_rgba(255,200,61,0.18)] disabled:shadow-none shrink-0"
              >
                <Send className="w-3.5 h-3.5" />
                <span className="font-display">{sending ? 'Mengirim…' : 'Kirim'}</span>
              </button>
            </div>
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
          WorkItem yang ditugaskan ({sessionWorkItems.length})
        </div>
        {sessionWorkItems.length === 0 ? (
          <div className="p-4 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] text-hq-muted text-center">
            Belum ada WorkItem formal untuk sesi ini.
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
          Berkas berubah ({session.filesChanged.length})
        </div>
        {session.filesChanged.length === 0 ? (
          <div className="p-4 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] text-hq-muted text-center">
            Belum ada berkas berubah yang tercatat di sesi ini.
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
          Hasil verifikasi ({sessionEvidence.length})
        </div>
        {sessionEvidence.length === 0 ? (
          <div className="p-4 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] text-hq-muted text-center">
            Belum ada bukti yang terkait dengan sesi ini.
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
        Lingkungan sesi
      </div>
      <div className="rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 divide-y divide-hq-gunmetal/35">
        {[
          [
            'Agen',
            session.agentName
              ? session.agentId
                ? `${session.agentName} (${session.agentId})`
                : session.agentName
              : 'Unlinked session',
          ],
          ...(session.runtime
            ? [
                ['ID sesi Agent HQ', session.runtime.hqSessionId],
                ['ID sesi native', session.runtime.nativeSessionId ?? 'belum teramati'],
                ['Attempt terakhir', session.runtime.latestAttemptId ?? '—'],
                ['Sesi Executor', session.runtime.latestExecutorSessionId ?? '—'],
                ['Jumlah attempt', String(session.runtime.attemptCount)],
                ['Workspace', session.runtime.workspaceName],
                ['Status (dari bukti)', session.statusLabel ?? session.status],
                ['Fase Executor', session.runtime.latestPhase ?? '—'],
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
                ['Kursor event', String(session.runtime.eventCursor)],
                ['Token', session.sessionMeta.tokensUsed],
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
