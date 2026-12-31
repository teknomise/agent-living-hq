import type { SessionBadge } from '../lib/sessionBadge';

const TONE = {
  live: 'bg-[#C0392B] text-white shadow-sm',
  quiet: 'bg-hq-steel border border-hq-gunmetal/70 text-hq-platinum',
  warn: 'bg-[#2A2416] border border-hq-gold-warm/75 text-hq-gold-primary',
};

export function SessionBadgeMark({ badge }: { badge?: SessionBadge }) {
  if (!badge) return null;
  return (
    <span
      data-session-badge={badge.label}
      title={badge.tone === 'live' ? 'Executor melaporkan proses OpenCode aktif' : undefined}
      className={`inline-flex items-center px-1.5 py-0.5 rounded text-[10px] font-bold tracking-wider uppercase shrink-0 ${TONE[badge.tone]}`}
    >
      {badge.label}
    </span>
  );
}
