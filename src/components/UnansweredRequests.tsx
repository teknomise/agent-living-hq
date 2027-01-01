import type { Unanswered } from '../lib/requestIds';

interface Props {
  requests: Unanswered[];
  busy: boolean;
  onRetry: (request: Unanswered) => void;
  onDiscard: (request: Unanswered) => void;
  /** The agent of a session, so that it is said which one an instruction was for. */
  nameOf?: (sessionId: string) => string | undefined;
}

/** What was sent and not answered, also before a reload (E0403-R2). Sending it again is the same request. */
export function UnansweredRequests({ requests, busy, onRetry, onDiscard, nameOf }: Props) {
  if (requests.length === 0) return null;
  const button =
    'rounded-md border border-amber-500/60 px-2.5 py-1 text-[12px] font-medium text-amber-300 hover:bg-amber-500/10 disabled:opacity-50';
  return (
    <div className="border-b border-amber-500/40 bg-[#2A2212] px-4 py-2 space-y-1.5" aria-label="Permintaan belum dijawab">
      {requests.map((r) => (
        <div key={r.id} data-client-request-id={r.id} className="flex flex-wrap items-center gap-2 text-[12px] text-slate-100">
          <span className="min-w-0 flex-1 truncate">
            ⚠️ Belum diketahui hasilnya: {r.parts[0] === 'create' ? 'sesi baru' : `instruksi untuk ${nameOf?.(String(r.parts[1])) ?? 'sesi yang belum dimuat'}`} “{String(r.parts[2])}”
          </span>
          <button type="button" disabled={busy} className={button} onClick={() => onRetry(r)}>
            Kirim ulang (permintaan yang sama)
          </button>
          <button type="button" disabled={busy} className={button} onClick={() => onDiscard(r)}>
            Buang
          </button>
        </div>
      ))}
    </div>
  );
}
