// E05.06: one panel of the Multi-Agent workspace. Conversation, composer and control dock are the
// ones of the Communication workspace; this adds only the frame around them.
import { useEffect, useRef, useState } from 'react';
import {
  ArrowLeftRight, BellRing, Building2, Maximize2, MessageSquare, Minimize2, MoreHorizontal, Repeat, SquareTerminal, Wifi, WifiOff, X,
} from 'lucide-react';
import type { AgentSession, AttentionRequest, RequestDecisionActions, SessionDraftState } from '../types/agentHq';
import { getUnresolvedRequestsForSession } from '../lib/attention';
import { OWN_LINE } from '../lib/queue';
import { plain, workSummary } from '../lib/panelSummary';
import { AgentAvatar } from './AgentAvatar';
import { ControlDock, type DockHandlers } from './ControlDock';
import { ConversationTimeline, MessageComposer } from './ConversationTimeline';
import { SessionBadgeMark } from './SessionBadgeMark';

export interface PanelShared extends RequestDecisionActions {
  currentUsername: string;
  attentionRequests: AttentionRequest[];
  highlightedRequestId: string | null;
  scrollTrigger: number;
  /** The one session whose words arrive as they are said. */
  liveSessionId: string | null;
  linkUp: boolean;
  drafts: Record<string, SessionDraftState>;
  onDraftChange: (sessionId: string, next: SessionDraftState) => void;
  onSendMessage: (sessionId: string, text: string) => void | Promise<unknown>;
  /** Sessions with an instruction under way. */
  sending: Record<string, boolean>;
  sendError: (sessionId: string) => string | null;
  dockFor: (sessionId: string) => DockHandlers;
  onOpenComms: (sessionId: string) => void;
  onOpenOffice: (sessionId: string) => void;
  onOpenTerminal: (sessionId: string) => void;
}

interface Props extends PanelShared {
  index: number;
  session: AgentSession;
  active: boolean;
  enlarged: boolean;
  /** Side panel of the focus view: a summary; choosing it makes it the main one. */
  compact: boolean;
  /** Little room: the permission card and the dock say less. */
  dense: boolean;
  /** Other panels this one can change places with. */
  others: { index: number; label: string }[];
  onActivate: () => void;
  onEnlarge: () => void;
  onRemove: () => void;
  onReplace: () => void;
  onSwap: (other: number) => void;
}

const ICON = 'p-1.5 rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel cursor-pointer shrink-0';
const ITEM = 'w-full flex items-center gap-2 px-3 py-2 text-left text-[12px] text-hq-platinum hover:bg-hq-steel cursor-pointer';

const FOOT = 'shrink-0 border-t border-hq-gunmetal/45 px-3 py-1.5 text-left text-[11.5px] text-hq-muted hover:text-hq-gold-primary cursor-pointer';
const LOADING_MS = 2_000;
/** How much a session has said and done, as far as the page has it. */
const said = (s: AgentSession) =>
  s.timeline.reduce((n, i) => n + (i.kind === 'agent_message' ? i.text.length + (i.activities?.length ?? 0) : 1), 0);
/** A panel too low for everything: what the header says already is left out. */
const SHORT = [
  '[@container(max-height:440px)]:[&_[data-panel-summary]]:hidden',
  '[@container(max-height:440px)]:[&_[data-dock-facts]]:hidden',
  '[@container(max-height:440px)]:[&_form]:!p-1.5',
  '[@container(max-height:440px)]:[&_form>div>div]:!p-1.5',
  '[@container(max-height:440px)]:[&_form:has([data-send-block])]:hidden',
].join(' ');

function Fact({ name, children }: { name: string; children: string }) {
  return (
    <div>
      <dt className="text-[10.5px] font-mono uppercase tracking-wide text-hq-muted">{name}</dt>
      <dd className="text-hq-platinum line-clamp-2 break-words">{children}</dd>
    </div>
  );
}

export function MultiPanel(props: Props) {
  const { index, session, active, enlarged, compact, dense, others, attentionRequests, linkUp, liveSessionId } = props;
  const [menu, setMenu] = useState(false);
  const menuBox = useRef<HTMLDivElement>(null);
  const asking = getUnresolvedRequestsForSession(attentionRequests, session.id);
  const runtime = session.runtime;
  const needsDock = asking.length > 0 || (runtime?.pendingPermissions.length ?? 0) > 0;
  const error = props.sendError(session.id);

  // Said or done without having been looked at: a change of state the server timed, or more words.
  // What arrives just after the panel appears is only being loaded, and is not news.
  const stamp = `${session.lastActivityEventMs}|${session.statusLabel}`;
  const size = said(session);
  const appeared = useRef(Date.now());
  const seen = useRef({ stamp, size });
  if (active || session.timeline.length === 0 || Date.now() - appeared.current < LOADING_MS) seen.current = { stamp, size };
  const fresh = !active && (stamp !== seen.current.stamp || size > seen.current.size);

  useEffect(() => {
    if (!menu) return;
    const away = (e: MouseEvent) => {
      if (!menuBox.current?.contains(e.target as Node)) setMenu(false);
    };
    window.addEventListener('mousedown', away);
    return () => window.removeEventListener('mousedown', away);
  }, [menu]);

  // LIVE is said only of the conversation that does arrive live.
  const badge =
    session.stateBadge?.label === 'LIVE' && session.id !== liveSessionId ? { label: 'SNAPSHOT', tone: 'quiet' as const } : session.stateBadge;
  const connection = !linkUp ? 'Terputus' : (runtime?.control.connection ?? 'Tersambung');
  const connected = connection === 'Tersambung';
  const status = runtime?.control.execution ?? session.statusLabel ?? session.status;
  const position = runtime?.queue?.position;
  const work = compact ? workSummary(session.timeline) : null;
  const note = plain(session.lastActivitySummary ?? '');
  // Without the words of the run (only one is streamed), a request says what the agent is at.
  const request = runtime?.pendingPermissions[0];
  const asked = request ? `Meminta izin ${request.action}: ${request.resources[0] ?? ''}` : null;

  return (
    <section
      data-panel={index}
      data-panel-session={session.id}
      data-active={active || undefined}
      aria-label={`Panel ${index + 1}: ${session.agentName}, ${status}${active ? ', aktif' : ''}`}
      // Taking a panel out does not choose it first.
      onClickCapture={(e) => !active && !compact && !(e.target as Element).closest('[data-remove]') && props.onActivate()}
      onFocusCapture={(e) => !active && !compact && e.target.matches(':focus-visible') && props.onActivate()}
      className={`h-full w-full min-h-0 min-w-0 flex flex-col rounded-lg border bg-hq-deep overflow-hidden [container-type:size] ${SHORT} ${
        active ? 'border-hq-gold-primary shadow-[0_0_0_1px_rgba(255,200,61,0.35)]' : 'border-hq-gunmetal/60'
      }`}
    >
      <header className={`shrink-0 flex items-center gap-2 px-2.5 py-1.5 border-b hq-surface-header ${active ? 'border-hq-gold-warm/60' : 'border-hq-gunmetal/55'}`}>
        <AgentAvatar sessionId={session.id} size={compact ? 28 : 34} />
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5 min-w-0">
            <h3 className="truncate font-display text-[13px] font-bold text-hq-platinum" title={session.agentName}>
              {session.agentName}
            </h3>
            <SessionBadgeMark badge={badge} />
            {fresh && (
              <span data-new className="shrink-0 rounded px-1 text-[10px] font-bold uppercase text-hq-deep bg-hq-gold-primary">
                Baru
              </span>
            )}
          </div>
          <div className="flex items-center gap-1.5 text-[10.5px] font-mono text-hq-muted min-w-0 whitespace-nowrap">
            <span className="truncate max-w-[40%]" title={session.project}>{session.project}</span>
            <span aria-hidden="true">·</span>
            <span data-panel-status className="truncate text-hq-platinum">{status}</span>
            <span
              data-panel-connection={connection}
              title={`Koneksi: ${connection}`}
              className={`inline-flex items-center gap-1 shrink-0 ${connected ? '' : 'text-hq-gold-primary'}`}
            >
              {connected ? <Wifi aria-hidden="true" className="w-3 h-3" /> : <WifiOff aria-hidden="true" className="w-3 h-3" />}
              <span className={connected ? 'sr-only' : ''}>{connection}</span>
            </span>
            {asking.length > 0 && (
              <span data-panel-attention className="inline-flex items-center gap-1 shrink-0 font-semibold text-hq-gold-primary">
                <BellRing aria-hidden="true" className="w-3 h-3" />
                {asking.length}
                <span className="sr-only"> permintaan perlu perhatian</span>
              </span>
            )}
          </div>
        </div>
        {compact ? (
          <button type="button" onClick={props.onActivate} aria-label={`Jadikan ${session.agentName} panel utama`} title="Jadikan panel utama" className={ICON}>
            <ArrowLeftRight className="w-3.5 h-3.5" />
          </button>
        ) : (
          <button
            type="button"
            onClick={props.onEnlarge}
            aria-pressed={enlarged}
            aria-label={enlarged ? 'Kembalikan susunan' : 'Perbesar panel'}
            title={enlarged ? 'Kembalikan susunan (Esc)' : 'Perbesar panel'}
            className={ICON}
          >
            {enlarged ? <Minimize2 className="w-3.5 h-3.5" /> : <Maximize2 className="w-3.5 h-3.5" />}
          </button>
        )}
        <div
          ref={menuBox}
          className="relative shrink-0"
          onKeyDown={(e) => {
            const { key: pressed } = e;
            if (pressed === 'Escape' && menu) {
              e.stopPropagation();
              setMenu(false);
            }
          }}
        >
          <button type="button" onClick={() => setMenu((m) => !m)} aria-haspopup="true" aria-expanded={menu} aria-label="Pilihan panel" title="Pilihan panel" className={ICON}>
            <MoreHorizontal className="w-3.5 h-3.5" />
          </button>
          {menu && (
            <div className="absolute right-0 top-full mt-1 z-20 w-52 rounded-lg border border-hq-gunmetal/85 bg-[#0E1C2B] py-1 shadow-2xl" onClick={() => setMenu(false)}>
              <button type="button" className={ITEM} onClick={props.onReplace}>
                <Repeat aria-hidden="true" className="w-3.5 h-3.5 text-hq-muted" /> Ganti sesi
              </button>
              {others.map((o) => (
                <button key={o.index} type="button" className={ITEM} onClick={() => props.onSwap(o.index)}>
                  <ArrowLeftRight aria-hidden="true" className="w-3.5 h-3.5 text-hq-muted shrink-0" />
                  <span className="truncate">Tukar dengan {o.label}</span>
                </button>
              ))}
              <button type="button" className={ITEM} onClick={() => props.onOpenComms(session.id)}>
                <MessageSquare aria-hidden="true" className="w-3.5 h-3.5 text-hq-muted" /> Buka di Comms
              </button>
              {runtime && (
                <button type="button" className={ITEM} onClick={() => props.onOpenTerminal(session.id)}>
                  <SquareTerminal aria-hidden="true" className="w-3.5 h-3.5 text-hq-muted" /> Buka Terminal
                </button>
              )}
              <button type="button" className={ITEM} onClick={() => props.onOpenOffice(session.id)}>
                <Building2 aria-hidden="true" className="w-3.5 h-3.5 text-hq-muted" /> Lihat di Office
              </button>
            </div>
          )}
        </div>
        <button type="button" data-remove onClick={props.onRemove} aria-label="Keluarkan dari panel" title="Keluarkan dari panel (sesi tetap berjalan)" className={ICON}>
          <X className="w-3.5 h-3.5" />
        </button>
      </header>

      {(position || note) && !compact && (
        <p data-panel-summary className="shrink-0 px-3 py-1 border-b border-hq-gunmetal/35 text-[11px] text-hq-muted truncate" title={note}>
          {position ? <span className="text-hq-platinum">{OWN_LINE}: {position}. </span> : null}
          {note}
        </p>
      )}

      {work ? (
        <dl data-panel-brief className="flex-1 min-h-0 overflow-hidden px-3 py-2 space-y-1.5 text-[12px]">
          {asking.length > 0 && (
            <div className="rounded-md border border-amber-500/60 bg-[#2A2212] px-2 py-1 text-amber-200">
              <dt className="sr-only">Perhatian</dt>
              <dd className="line-clamp-2">{asking[0].title}</dd>
            </div>
          )}
          <Fact name="Pekerjaan">{work.task ?? note ?? 'Belum ada instruksi.'}</Fact>
          <Fact name="Terbaru">{asked ?? work.latest ?? 'Belum ada jawaban.'}</Fact>
          {position ? <p className="text-hq-platinum">{OWN_LINE}: {position}.</p> : null}
          <p className="text-[11px] font-mono text-hq-muted">
            {status} · status berubah {session.lastActivityAt}
          </p>
        </dl>
      ) : (
      <ConversationTimeline
        session={session}
        currentUsername={props.currentUsername}
        attentionRequests={attentionRequests}
        workItems={[]}
        highlightedRequestId={asking.some((r) => r.id === props.highlightedRequestId) ? props.highlightedRequestId : null}
        scrollTrigger={props.scrollTrigger}
        compact
        onViewEvidence={() => props.onOpenComms(session.id)}
        onPermissionDecision={props.onPermissionDecision}
        onUserInputReply={props.onUserInputReply}
        onResolveBlockedRequest={props.onResolveBlockedRequest}
        onWorkReviewDecision={props.onWorkReviewDecision}
      />
      )}

      {!compact && (active || needsDock) && runtime && (
        <ControlDock {...props.dockFor(session.id)} dense={dense} session={session} attentionRequests={attentionRequests} onDetails={() => props.onOpenComms(session.id)} />
      )}
      {!compact && error && (
        <div role="alert" className="mx-2.5 rounded-lg border border-hq-red/55 bg-[#261216] px-3 py-1.5 text-[11.5px] text-hq-platinum">
          {error}
        </div>
      )}
      {/* Kept while it is not shown, so that a send under way is remembered. */}
      <div className={active && !compact ? 'shrink-0' : 'hidden'}>
        <MessageComposer session={session} compact draft={props.drafts[session.id]} onDraftChange={props.onDraftChange} onSendMessage={props.onSendMessage} sending={props.sending[session.id]} />
      </div>
      {compact ? (
        <button type="button" onClick={props.onActivate} className={FOOT}>
          {needsDock ? 'Perlu Anda. Buka sebagai panel utama' : 'Buka sebagai panel utama'}
        </button>
      ) : (
        !active && !runtime?.sendBlock && (
          <button type="button" onClick={props.onActivate} className={FOOT}>
            Tulis instruksi di panel ini…
          </button>
        )
      )}
    </section>
  );
}
