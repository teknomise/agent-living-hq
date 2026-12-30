import { BellRing } from 'lucide-react';
import type { AttentionRequest } from '../types/agentHq';
import { getUnresolvedRequestsForSession } from '../lib/attention';

interface Props {
  requests: AttentionRequest[];
  sessionId: string;
  busy: boolean;
  onAction: (requestId: string, action: 'acknowledge' | 'dismiss' | 'retry_now') => void;
}

/**
 * What needs a human in this session and has no permission card of its own (E04.07): failures,
 * unproven executions, blocked instructions, and requests that cannot be confirmed right now.
 */
export function AttentionCards({ requests, sessionId, busy, onAction }: Props) {
  const open = getUnresolvedRequestsForSession(requests, sessionId).filter(
    (r) => r.type !== 'permission_required' || r.status === 'unknown',
  );
  if (open.length === 0) return null;
  const button =
    'rounded-md border border-hq-gunmetal/70 px-3 py-1.5 text-[12px] font-medium text-hq-platinum hover:bg-hq-steel disabled:opacity-50';
  return (
    <div className="px-4 pb-2 space-y-2" aria-label="Butuh perhatian">
      {open.map((r) => (
        <div
          key={r.id}
          role="group"
          data-attention-id={r.id}
          aria-label={r.title}
          className="rounded-xl border border-amber-500/60 bg-[#2A2212] px-3.5 py-3"
        >
          <div className="flex items-center gap-2 text-amber-400 text-[12px] font-semibold uppercase tracking-wide">
            <BellRing className="h-4 w-4" aria-hidden="true" />
            {r.title}
          </div>
          <div className="mt-1.5 text-[13px] text-slate-100 break-words">{r.description}</div>
          {r.resolutionNote && <div className="mt-1 text-[12px] text-slate-400">{r.resolutionNote}</div>}
          <div className="mt-2.5 flex gap-2">
            {!r.acknowledged && (
              <button type="button" disabled={busy} className={button} onClick={() => onAction(r.id, 'acknowledge')}>
                Sudah saya lihat
              </button>
            )}
            {r.actions?.includes('retry_now') && (
              <button type="button" disabled={busy} className={button} onClick={() => onAction(r.id, 'retry_now')}>
                Coba lagi
              </button>
            )}
            {r.actions?.includes('dismiss') && (
              <button type="button" disabled={busy} className={button} onClick={() => onAction(r.id, 'dismiss')}>
                Tandai sudah ditangani
              </button>
            )}
          </div>
        </div>
      ))}
    </div>
  );
}
