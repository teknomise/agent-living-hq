import { ShieldAlert } from 'lucide-react';
import type { RuntimePermission } from '../types/agentHq';

interface Props {
  permissions: RuntimePermission[];
  busy: boolean;
  onReply: (requestId: string, decision: 'once' | 'reject') => void;
  /** The request whose decision is on its way. */
  deciding?: string | null;
  /** Why nothing can be approved now; refusing stays possible. */
  approveBlock?: string | null;
}

/**
 * Kartu izin untuk permintaan yang BENAR-BENAR diajukan runtime native (E03.05). Hanya dua
 * keputusan yang ditawarkan: izinkan sekali, atau tolak. "Selalu izinkan" (aturan permanen)
 * sengaja tidak ada. Tidak ada kartu bila runtime tidak meminta apa pun.
 */
export function RuntimePermissionCards({ permissions, busy, onReply, deciding = null, approveBlock = null }: Props) {
  if (permissions.length === 0) return null;
  return (
    <div className="space-y-2" aria-label="Permintaan izin OpenCode">
      {permissions.map((p) => (
        <div
          key={p.id}
          role="group"
          data-request-id={p.id}
          aria-label={`Permintaan izin ${p.action}`}
          className="rounded-xl border border-amber-500/60 bg-[#2A2212] px-3.5 py-3"
        >
          <div className="flex items-center gap-2 text-amber-400 text-[12px] font-semibold uppercase tracking-wide">
            <ShieldAlert className="h-4 w-4" aria-hidden="true" />
            OpenCode meminta izin: {p.action}
          </div>
          <div className="mt-1.5 text-[13px] text-slate-100 font-mono break-all">
            {p.resources.length > 0 ? p.resources.join(', ') : '(tanpa sumber daya disebut)'}
          </div>
          {p.message && <div className="mt-1 text-[12px] text-slate-400">{p.message}</div>}
          {p.patch && (
            <pre className="mt-2 max-h-40 overflow-auto rounded-md bg-black/40 p-2 text-[11px] leading-snug text-slate-300">
              {p.patch}
            </pre>
          )}
          <div className="mt-2.5 flex gap-2">
            <button
              type="button"
              disabled={busy || deciding === p.id || approveBlock !== null}
              onClick={() => onReply(p.id, 'once')}
              className="rounded-md border border-emerald-500/60 px-3 py-1.5 text-[12px] font-medium text-emerald-400 hover:bg-emerald-500/10 disabled:opacity-50"
            >
              Izinkan sekali
            </button>
            <button
              type="button"
              disabled={busy || deciding === p.id}
              onClick={() => onReply(p.id, 'reject')}
              className="rounded-md border border-red-500/60 px-3 py-1.5 text-[12px] font-medium text-red-400 hover:bg-red-500/10 disabled:opacity-50"
            >
              Tolak
            </button>
          </div>
          {(deciding === p.id || approveBlock) && (
            <p role="status" className="mt-1.5 text-[11.5px] text-amber-200">
              {deciding === p.id ? 'Keputusan sedang dikirim…' : approveBlock}
            </p>
          )}
        </div>
      ))}
    </div>
  );
}
