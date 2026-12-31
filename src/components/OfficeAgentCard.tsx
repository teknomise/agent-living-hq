// E05.03: what is known of one agent. Titles, states and times only: no commands, no contents.
// Batch 2.1: who and how it stands first, technical identity last and closed.
import { useLayoutEffect, useRef, useState } from 'react';
import { X } from 'lucide-react';
import type { Character } from '../lib/officeActivity';
import { ATTENTION_LABEL } from './OfficeCharacters';

const CONNECTION = {
  live: 'Langsung dari server',
  stale: 'Data lama (koneksi terputus)',
  disconnected: 'Executor tidak terhubung',
};

export interface Anchor {
  left: number;
  right: number;
  top: number;
}

interface Props {
  character: Character;
  /** Where the character is, within the positioned parent. */
  anchor: Anchor;
  pinned: boolean;
  onClose: () => void;
  onOpenCommunication: () => void;
  onOpenAttention: () => void;
  onPointerEnter: () => void;
  onPointerLeave: () => void;
}

function Row({ name, value }: { name: string; value: string }) {
  return (
    <div className="flex gap-2">
      <dt className="w-[72px] shrink-0 text-hq-muted">{name}</dt>
      <dd className="min-w-0 break-words text-hq-platinum">{value}</dd>
    </div>
  );
}

export function OfficeAgentCard({
  character: c, anchor, pinned, onClose, onOpenCommunication, onOpenAttention, onPointerEnter, onPointerLeave,
}: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ left: -9999, top: 0 });
  const [whole, setWhole] = useState(false);
  const long = c.objective.length > 70;

  // Beside the character, never over it, and within the office.
  useLayoutEffect(() => {
    const card = ref.current;
    const parent = card?.offsetParent as HTMLElement | null;
    if (!card || !parent) return;
    const [w, h] = [card.offsetWidth, card.offsetHeight];
    const fitsRight = anchor.right + 10 + w <= parent.clientWidth - 6;
    const left = fitsRight ? anchor.right + 10 : Math.max(6, anchor.left - 10 - w);
    const top = Math.max(6, Math.min(anchor.top - 8, parent.clientHeight - h - 6));
    setAt((was) => (was.left === left && was.top === top ? was : { left, top }));
  });

  const at_ = new Date(c.lastActivityMs).toLocaleTimeString('id-ID', { hour: '2-digit', minute: '2-digit', second: '2-digit' });

  return (
    <div
      ref={ref}
      role="dialog"
      aria-label={`Info agen ${c.name}`}
      data-agent-card={c.sessionId}
      onPointerEnter={onPointerEnter}
      onPointerLeave={onPointerLeave}
      className="absolute z-30 w-[284px] max-h-[calc(100%-12px)] overflow-y-auto rounded-lg bg-[#0E1C2B] border border-hq-gunmetal/85 shadow-2xl p-3 text-[12px] leading-relaxed"
      style={at}
    >
      <div className="flex items-center justify-between gap-2">
        <span className="font-display text-[14px] font-bold text-hq-platinum truncate">{c.name}</span>
        {pinned && (
          <button type="button" aria-label="Tutup info agen" onClick={onClose} className="p-0.5 text-hq-muted hover:text-hq-platinum cursor-pointer">
            <X className="w-3.5 h-3.5" />
          </button>
        )}
      </div>
      <div className="mt-1 mb-2 flex flex-wrap items-center gap-1.5 text-[11px] font-semibold">
        <span className="px-1.5 py-0.5 rounded bg-hq-steel border border-hq-gunmetal/70 text-hq-platinum">{c.status}</span>
        {c.connection !== 'live' && (
          <span className="px-1.5 py-0.5 rounded bg-[#2A2416] border border-hq-gold-warm/75 text-hq-gold-primary">{CONNECTION[c.connection]}</span>
        )}
        {c.attention && (
          <span className="px-1.5 py-0.5 rounded border border-hq-gold-warm/75 text-hq-gold-primary">{ATTENTION_LABEL[c.attention.kind] ?? 'Perlu perhatian'}</span>
        )}
      </div>
      <div className="text-hq-muted">Pekerjaan</div>
      <div className={`text-hq-platinum break-words ${whole ? '' : 'line-clamp-2'}`} title={c.objective}>
        {c.objective}
      </div>
      {long && pinned && (
        <button type="button" onClick={() => setWhole((w) => !w)} aria-expanded={whole} className="text-[11px] text-hq-gold-primary hover:underline cursor-pointer">
          {whole ? 'Ringkas' : 'Selengkapnya'}
        </button>
      )}
      <dl className="mt-2 space-y-0.5">
        <Row name="Aktivitas" value={c.label} />
        <Row name="Terakhir" value={`pukul ${at_}`} />
        <Row name="Workspace" value={c.workspace} />
        <Row name="Runtime" value={`${c.runtime} · ${c.model ?? 'model belum dilaporkan'}`} />
      </dl>
      <div className="mt-2 flex gap-1.5">
        <button type="button" onClick={onOpenCommunication} className="flex-1 px-2 py-1 rounded-md hq-surface-recessed border border-hq-gunmetal/70 text-hq-platinum hover:border-hq-gold-primary cursor-pointer">
          Buka percakapan
        </button>
        {c.attention && (
          <button type="button" onClick={onOpenAttention} className="flex-1 px-2 py-1 rounded-md border border-hq-gold-warm/75 text-hq-gold-primary hover:bg-hq-elevated cursor-pointer">
            Buka permintaan
          </button>
        )}
      </div>
      {pinned && (
        <details className="mt-2 text-[11px]">
          <summary className="cursor-pointer text-hq-muted hover:text-hq-platinum">Detail teknis</summary>
          <dl className="mt-1 space-y-0.5">
            <Row name="ID sesi" value={c.sessionId} />
            <Row name="Koneksi" value={CONNECTION[c.connection]} />
          </dl>
        </details>
      )}
    </div>
  );
}
