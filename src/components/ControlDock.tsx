// E05.07: the control dock. One component for Comms and for the inspector of the Office, so that a
// session is read and controlled the same way in both. It offers only what the server can do; the
// reason a control cannot be used is written next to it.
import { useId } from 'react';
import { BellRing, Info, ListX, Loader2, RefreshCw, Square, Wrench } from 'lucide-react';
import type { AgentSession, AttentionRequest } from '../types/agentHq';
import type { ControlState } from '../lib/controls';
import { getUnresolvedRequestsForSession } from '../lib/attention';
import { RuntimePermissionCards } from './RuntimePermissionCards';

/** The commands of the dock. What is under way for a session is one of these names. */
export interface DockHandlers {
  /** What of this session is being sent right now; null = nothing. */
  busy: string | null;
  /** `again`: the stop is repeated because the earlier one was not proven. */
  onStop: (sessionId: string, attemptId: string | null, queued: boolean, again?: boolean) => void;
  onCheck: (sessionId: string, control: ControlState) => void;
  onReply: (sessionId: string, requestId: string, decision: 'once' | 'reject') => void;
  onAttention: (requestId: string, action: 'acknowledge' | 'dismiss' | 'retry_now') => void;
}

interface Props extends DockHandlers {
  session: AgentSession;
  attentionRequests: AttentionRequest[];
  onDetails: () => void;
  /** A dock for a small panel (E05.06). */
  dense?: boolean;
}

const BUTTON = 'inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-[12px] font-semibold cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed';
const PLAIN = `${BUTTON} bg-[#122232] hover:bg-hq-steel border-hq-gunmetal/70 text-hq-platinum`;
const RED = `${BUTTON} bg-[#261216] hover:bg-[#341a1f] border-hq-red/55 text-[#FF8A7A]`;
const AMBER = `${BUTTON} bg-[#2A2212] hover:bg-[#3a2f17] border-amber-500/60 text-amber-300`;

export function ControlDock({ session, attentionRequests, busy, onStop, onCheck, onReply, onAttention, onDetails, dense = false }: Props) {
  // One dock per panel: the reason of one is not read out for the button of another.
  const whyId = useId();
  const runtime = session.runtime;
  if (!runtime) return null;
  const c = runtime.control;
  const items = getUnresolvedRequestsForSession(attentionRequests, session.id).filter(
    (r) => r.type !== 'permission_required' || r.status === 'unknown',
  );
  // The conversation already says why it ended: the words are not repeated here, only the buttons.
  const lastReply = [...session.timeline].reverse().find((i) => i.kind === 'agent_message');
  const said = Boolean(lastReply?.kind === 'agent_message' && lastReply.notices?.some((n) => n.tone !== 'info'));
  const stopping = busy === 'stop';
  const why = [c.stop?.disabled, c.cancelQueue?.disabled].find(Boolean) ?? null;
  const facts: [string, string, boolean][] = [
    ['Eksekusi', c.execution, ['stop_unverified', 'unknown', 'disconnected', 'failed', 'quota', 'blocked', 'permission'].includes(c.kind)],
    ['Koneksi', c.connection, c.connection !== 'Tersambung'],
    ['Data', c.data, c.data !== 'Terkini'],
    ['Perhatian', c.attention, c.attention !== 'Tidak ada'],
  ];

  return (
    <div
      data-dock
      data-state={c.kind}
      role="region"
      aria-label="Kontrol sesi"
      className={`shrink-0 overflow-y-auto border-t border-hq-gunmetal/55 bg-[#0B1622] ${dense ? 'max-h-[75%]' : 'max-h-[46%]'}`}
    >
      <div className={`max-w-3xl mx-auto space-y-2 ${dense ? 'px-2 py-1.5' : 'px-3.5 py-2'}`}>
        <RuntimePermissionCards
          key={session.id}
          permissions={runtime.pendingPermissions}
          // Any command of this session under way: a decision pressed now would be dropped.
          busy={busy !== null && busy !== 'send' && busy !== 'other'}
          deciding={c.deciding ?? (busy?.startsWith('reply:') ? busy.slice(6) : null)}
          approveBlock={c.approveBlock}
          dense={dense}
          asker={`${session.agentName} · ${session.project}`}
          onReply={(requestId, decision) => onReply(session.id, requestId, decision)}
        />

        {items.map((r) => {
          const quiet = said && (r.type === 'execution_failed' || r.type === 'delivery_uncertain' || Boolean(r.actions?.includes('retry_now')));
          return (
            <div key={r.id} role="group" data-attention-id={r.id} aria-label={r.title} className="flex flex-wrap items-center gap-2">
              {!quiet && (
                <div className="w-full flex items-start gap-2 text-[12px] text-hq-platinum">
                  <BellRing aria-hidden="true" className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
                  <span className="min-w-0 break-words">
                    <strong className="text-amber-300">{r.title}.</strong> {r.description}
                    {r.resolutionNote && <span className="text-hq-muted"> {r.resolutionNote}</span>}
                  </span>
                </div>
              )}
              {r.actions?.includes('retry_now') && (
                <button type="button" disabled={busy !== null || c.data === 'Lama'} className={AMBER} onClick={() => onAttention(r.id, 'retry_now')}>
                  Coba lagi
                </button>
              )}
              {r.actions?.includes('dismiss') && (
                <button type="button" disabled={busy !== null} className={PLAIN} onClick={() => onAttention(r.id, 'dismiss')}>
                  Tandai sudah ditangani
                </button>
              )}
              {!r.acknowledged && (
                <button type="button" disabled={busy !== null} className={PLAIN} onClick={() => onAttention(r.id, 'acknowledge')}>
                  Sudah saya lihat
                </button>
              )}
            </div>
          );
        })}

        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
          <dl data-dock-facts hidden={dense} className="flex [&[hidden]]:hidden flex-wrap items-center gap-x-3 gap-y-0.5 text-[11px] font-mono min-w-0">
            {facts.map(([name, value, warn]) => (
              <div key={name} className="flex items-center gap-1">
                <dt className="text-hq-muted">{name}:</dt>
                <dd data-fact={name} className={warn ? 'text-amber-300' : 'text-hq-platinum'}>{value}</dd>
              </div>
            ))}
          </dl>

          <div className="flex flex-wrap items-center gap-2">
            {c.stop && (
              <button
                type="button"
                className={RED}
                disabled={busy !== null || c.stop.disabled !== null}
                aria-describedby={c.stop.disabled ? whyId : undefined}
                onClick={() => onStop(session.id, c.attemptId, false, c.again)}
              >
                {stopping ? <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" /> : <Square aria-hidden="true" className="w-3.5 h-3.5" />}
                {stopping ? 'Menghentikan…' : c.stop.label}
              </button>
            )}
            {c.cancelQueue && (
              <button
                type="button"
                className={RED}
                disabled={busy !== null || c.cancelQueue.disabled !== null}
                title="Keluarkan instruksi ini dari antrean; belum ada proses yang dijalankan"
                onClick={() => onStop(session.id, c.attemptId, true)}
              >
                <ListX aria-hidden="true" className="w-3.5 h-3.5" />
                {stopping ? 'Membatalkan…' : 'Batalkan antrean'}
              </button>
            )}
            {c.check && (
              <button type="button" className={PLAIN} disabled={busy !== null} onClick={() => onCheck(session.id, c)}>
                <RefreshCw aria-hidden="true" className={`w-3.5 h-3.5 ${busy === 'check' ? 'animate-spin motion-reduce:animate-none' : ''}`} />
                {busy === 'check' ? 'Memeriksa…' : 'Periksa lagi'}
              </button>
            )}
            <button type="button" className={PLAIN} onClick={onDetails}>
              {['stop_unverified', 'unknown', 'disconnected'].includes(c.kind) ? (
                <><Wrench aria-hidden="true" className="w-3.5 h-3.5" />Detail &amp; pemulihan</>
              ) : (
                <><Info aria-hidden="true" className="w-3.5 h-3.5" />Info sesi</>
              )}
            </button>
          </div>
        </div>

        {(why || c.note) && (
          <p id={whyId} data-dock-note className="text-[11.5px] leading-snug text-hq-platinum/80">
            {[why, c.note].filter(Boolean).join(' ')}
          </p>
        )}
      </div>
    </div>
  );
}
