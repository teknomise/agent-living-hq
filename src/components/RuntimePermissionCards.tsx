import { oneClick, useUnsteady } from './steady';
import { keepPlaces, type Place } from '../lib/decisionGuard';
import { useEffect, useRef, useState } from 'react';
import type { MouseEvent } from 'react';
import { createPortal } from 'react-dom';
import { ShieldAlert, X } from 'lucide-react';
import type { RuntimePermission } from '../types/agentHq';
import { NO_CONTENT, permissionBrief, unseenChange } from '../lib/panelSummary';

interface Props {
  permissions: RuntimePermission[];
  busy: boolean;
  onReply: (requestId: string, decision: 'once' | 'reject') => void;
  /** The request whose decision is on its way. */
  deciding?: string | null;
  /** Why nothing can be approved now; refusing stays possible. */
  approveBlock?: string | null;
  /** A card for a small panel (E05.06): what does not fit is read in a window of its own. */
  dense?: boolean;
  /** Who asks, so that the window says whose request it is. */
  asker?: string;
}

const APPROVE = 'rounded-md border border-emerald-500/60 px-3 py-1.5 text-[12px] font-medium text-emerald-400 hover:bg-emerald-500/10 disabled:opacity-50 cursor-pointer disabled:cursor-not-allowed';
const REFUSE = 'rounded-md border border-red-500/60 px-3 py-1.5 text-[12px] font-medium text-red-400 hover:bg-red-500/10 disabled:opacity-50 cursor-pointer disabled:cursor-not-allowed';
const READ = 'rounded-md border border-amber-500/70 px-3 py-1.5 text-[12px] font-medium text-amber-300 hover:bg-amber-500/10 cursor-pointer';

/**
 * Kartu izin untuk permintaan yang BENAR-BENAR diajukan runtime native (E03.05). Hanya dua
 * keputusan yang ditawarkan: izinkan sekali, atau tolak. "Selalu izinkan" (aturan permanen)
 * sengaja tidak ada. Tidak ada kartu bila runtime tidak meminta apa pun.
 */
export function RuntimePermissionCards({ permissions, busy, onReply, deciding = null, approveBlock = null, dense = false, asker }: Props) {
  // The request being read in full, by its id: another one never takes its place.
  const [reading, setReading] = useState<string | null>(null);
  // An answered card keeps its place while others wait (below), so a second click of a double click
  // finds the card it was meant for. The short pause is only a second guard when the list changes.
  const places = useRef<Place<RuntimePermission>[]>([]);
  places.current = keepPlaces(places.current, permissions);
  const settling = useUnsteady(permissions.map((p) => p.id).join(' '));
  const read = dense ? permissions.find((p) => p.id === reading) : undefined;
  if (permissions.length === 0) return null;

  const decide = (p: RuntimePermission) => ({
    once: { disabled: busy || settling || deciding === p.id || approveBlock !== null, onClick: oneClick(() => { setReading(null); onReply(p.id, 'once'); }) },
    reject: { disabled: busy || settling || deciding === p.id, onClick: oneClick(() => { setReading(null); onReply(p.id, 'reject'); }) },
    status: deciding === p.id ? 'Keputusan sedang dikirim…' : approveBlock,
  });

  return (
    <div className="space-y-2" aria-label="Permintaan izin OpenCode">
      {places.current.map(({ item: p, done }) => {
        const d = done
          ? { once: { disabled: true, onClick: undefined }, reject: { disabled: true, onClick: undefined }, status: null }
          : decide(p);
        const brief = dense ? permissionBrief(p) : null;
        return (
          <div
            key={p.id}
            role="group"
            data-request-id={done ? undefined : p.id}
            data-request-done={done ? p.id : undefined}
            aria-label={done ? `Permintaan ${p.action} yang sudah diputuskan` : `Permintaan izin ${p.action}`}
            className={`rounded-xl border bg-[#2A2212] ${done ? 'border-slate-600 opacity-60' : 'border-amber-500/60'} ${dense ? 'px-2.5 py-2' : 'px-3.5 py-3'}`}
          >
            <div className="flex items-center gap-2 text-amber-400 text-[12px] font-semibold uppercase tracking-wide">
              <ShieldAlert className="h-4 w-4 shrink-0" aria-hidden="true" />
              {done ? 'Sudah diputuskan' : 'OpenCode meminta izin'}: {p.action}
            </div>
            <div data-permission-target className={`${dense ? 'mt-1 text-[12px]' : 'mt-1.5 text-[13px]'} text-slate-100 font-mono whitespace-pre-wrap break-all`}>
              {brief ? brief.target : p.resources.length > 0 ? p.resources.join('\n') : '(tanpa sumber daya disebut)'}
            </div>
            {brief?.summary && <div data-permission-summary className="text-[11.5px] text-slate-300">{brief.summary}</div>}
            {p.message && (!brief || brief.whole) && <div className="mt-1 text-[12px] text-slate-400 whitespace-pre-wrap">{p.message}</div>}
            {!dense && unseenChange(p) && <div className="mt-1 text-[12px] text-amber-200">{NO_CONTENT}</div>}
            {!dense && p.patch && (
              <pre className="mt-2 max-h-40 overflow-auto rounded-md bg-black/40 p-2 text-[11px] leading-snug text-slate-300">
                {p.patch}
              </pre>
            )}
            {!dense && p.extra && (
              <pre data-permission-extra className="mt-2 max-h-40 overflow-auto rounded-md bg-black/40 p-2 text-[11px] leading-snug text-slate-300 whitespace-pre-wrap break-all">
                {p.extra}
              </pre>
            )}
            <div className={`${dense ? 'mt-1.5' : 'mt-2.5'} flex flex-wrap gap-2`}>
              {brief && !brief.whole ? (
                <button type="button" className={READ} onClick={() => setReading(p.id)}>
                  Baca &amp; putuskan
                </button>
              ) : (
                <button type="button" {...d.once} className={APPROVE}>
                  Izinkan sekali
                </button>
              )}
              <button type="button" {...d.reject} className={REFUSE}>
                Tolak
              </button>
            </div>
            {d.status && (
              <p role="status" className="mt-1.5 text-[11.5px] text-amber-200">
                {d.status}
              </p>
            )}
          </div>
        );
      })}
      {read && <PermissionWindow permission={read} asker={asker} {...decide(read)} onClose={() => setReading(null)} />}
    </div>
  );
}

/** All of one request, in one scrolling area, with the decision under it. */
function PermissionWindow({
  permission: p, asker, once, reject, status, onClose,
}: {
  permission: RuntimePermission;
  asker?: string;
  once: { disabled: boolean; onClick?: (event: MouseEvent) => void };
  reject: { disabled: boolean; onClick?: (event: MouseEvent) => void };
  status: string | null;
  onClose: () => void;
}) {
  const body = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    // On the text, not on a decision: a key pressed by habit decides nothing.
    body.current?.focus();
    return () => opener?.focus?.();
  }, []);

  return createPortal(
    <div className="fixed inset-0 z-[60] flex items-center justify-center bg-[#060D16]/80 p-3" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-label={`Permintaan izin ${p.action}${asker ? ` dari ${asker}` : ''}`}
        data-permission-window={p.id}
        onKeyDown={(event) => {
          const { key: pressed, shiftKey } = event;
          event.stopPropagation();
          if (pressed === 'Escape') {
            event.preventDefault();
            onClose();
          }
          if (pressed !== 'Tab' || !box.current) return;
          const all = [...box.current.querySelectorAll<HTMLElement>('button, [tabindex="0"]')].filter((el) => !el.hasAttribute('disabled'));
          if (document.activeElement === (shiftKey ? all[0] : all[all.length - 1])) {
            event.preventDefault();
            (shiftKey ? all[all.length - 1] : all[0]).focus();
          }
        }}
        className="w-full max-w-3xl max-h-full flex flex-col rounded-xl border border-amber-500/70 bg-[#161207] shadow-2xl"
      >
        <div className="flex items-start justify-between gap-2 px-3.5 py-2.5 border-b border-amber-500/30">
          <div className="min-w-0">
            <h2 className="flex items-center gap-2 text-amber-400 text-[12.5px] font-semibold uppercase tracking-wide">
              <ShieldAlert className="h-4 w-4 shrink-0" aria-hidden="true" />
              Izin: {p.action}
            </h2>
            {asker && <p className="text-[11.5px] text-slate-300 break-words">Diminta oleh {asker}</p>}
          </div>
          <button type="button" onClick={onClose} aria-label="Tutup tanpa memutuskan" className="p-1.5 rounded-md text-slate-300 hover:bg-white/10 cursor-pointer">
            <X className="w-4 h-4" />
          </button>
        </div>
        <div ref={body} tabIndex={0} aria-label="Isi permintaan" data-permission-body className="min-h-0 flex-1 overflow-auto px-3.5 py-3 space-y-2">
          <div className="text-[13px] text-slate-100 font-mono whitespace-pre-wrap break-all">
            {p.resources.length > 0 ? p.resources.join('\n') : '(tanpa sumber daya disebut)'}
          </div>
          {p.message && <div className="text-[12px] text-slate-300 whitespace-pre-wrap">{p.message}</div>}
          {unseenChange(p) && <div className="text-[12px] text-amber-200">{NO_CONTENT}</div>}
          {p.extra && <pre data-permission-extra className="rounded-md bg-black/50 p-2 text-[11.5px] leading-snug text-slate-200 whitespace-pre-wrap break-all">{p.extra}</pre>}
          {p.patch && <pre className="rounded-md bg-black/50 p-2 text-[11.5px] leading-snug text-slate-200 whitespace-pre-wrap break-all">{p.patch}</pre>}
        </div>
        <div className="flex flex-wrap items-center gap-2 px-3.5 py-2.5 border-t border-amber-500/30">
          <button type="button" {...once} className={APPROVE}>Izinkan sekali</button>
          <button type="button" {...reject} className={REFUSE}>Tolak</button>
          {status && <p role="status" className="text-[11.5px] text-amber-200">{status}</p>}
        </div>
      </div>
    </div>,
    document.body,
  );
}
