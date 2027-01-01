// E05.06: choosing a session for a panel. It only chooses what is shown; nothing is started,
// stopped or removed here.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { Bell, Search, X } from 'lucide-react';
import type { AgentSession, AttentionRequest } from '../types/agentHq';
import { getUnresolvedRequestsForSession } from '../lib/attention';
import { matchesSession, sessionGroup, type SessionGroup } from '../lib/commsList';
import { AgentAvatar } from './AgentAvatar';
import { SessionBadgeMark } from './SessionBadgeMark';

type Filter = 'all' | 'needs' | 'active' | 'done' | 'problem';

const FILTERS: { id: Filter; label: string; groups: SessionGroup[] | null }[] = [
  { id: 'all', label: 'Semua', groups: null },
  { id: 'needs', label: 'Perlu Anda', groups: ['needs'] },
  { id: 'active', label: 'Aktif & antre', groups: ['working', 'queued'] },
  { id: 'done', label: 'Berakhir', groups: ['done'] },
  { id: 'problem', label: 'Bermasalah', groups: ['problem'] },
];

interface Props {
  sessions: AgentSession[];
  attentionRequests: AttentionRequest[];
  /** Session ids in the four places. */
  slots: (string | null)[];
  /** The panel being filled, from 0. */
  target: number;
  hasMore: boolean;
  onLoadMore: () => void;
  onChoose: (sessionId: string) => void;
  onClose: () => void;
  initialFilter?: Filter;
}

export function SessionPicker({ sessions, attentionRequests, slots, target, hasMore, onLoadMore, onChoose, onClose, initialFilter = 'all' }: Props) {
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<Filter>(initialFilter);
  const box = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    search.current?.focus();
    return () => opener?.focus?.();
  }, []);

  const rows = sessions.map((session) => {
    const asking = getUnresolvedRequestsForSession(attentionRequests, session.id).length;
    return { session, asking, group: sessionGroup(session, asking) };
  });
  const found = rows.filter((r) => matchesSession(r.session, query));
  const groups = FILTERS.find((f) => f.id === filter)!.groups;
  const shown = found
    .filter((r) => !groups || groups.includes(r.group))
    .sort((a, b) => Number(b.group === 'needs') - Number(a.group === 'needs'));

  const onKeyDown = (event: KeyboardEvent) => {
    const { key: pressed, shiftKey } = event;
    if (pressed === 'Escape') {
      event.stopPropagation();
      onClose();
      return;
    }
    if (pressed !== 'Tab' || !box.current) return;
    // The focus stays in the question until it is answered or closed.
    const all = [...box.current.querySelectorAll<HTMLElement>('button, input')].filter((el) => !el.hasAttribute('disabled'));
    const edge = shiftKey ? all[0] : all[all.length - 1];
    if (document.activeElement === edge) {
      event.preventDefault();
      (shiftKey ? all[all.length - 1] : all[0]).focus();
    }
  };

  return (
    <div className="absolute inset-0 z-30 flex items-start justify-center bg-[#060D16]/75 p-2 sm:p-6" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-label={`Pilih sesi untuk panel ${target + 1}`}
        data-session-picker
        onKeyDown={onKeyDown}
        className="w-full max-w-xl max-h-full flex flex-col rounded-xl border border-hq-gunmetal/80 bg-[#0B1622] shadow-2xl"
      >
        <div className="px-3.5 pt-3 pb-2.5 space-y-2 border-b border-hq-gunmetal/45">
          <div className="flex items-center justify-between gap-2">
            <h2 className="font-display text-[13px] font-bold text-hq-platinum">
              Pilih sesi untuk panel {target + 1}
              <span className="ml-2 font-mono font-normal text-hq-muted">{sessions.length}</span>
            </h2>
            <button type="button" onClick={onClose} aria-label="Tutup pemilih sesi" className="p-1.5 rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel cursor-pointer">
              <X className="w-4 h-4" />
            </button>
          </div>
          <div className="relative">
            <Search aria-hidden="true" className="w-3.5 h-3.5 text-hq-muted absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              ref={search}
              type="search"
              value={query}
              onChange={({ target: t }) => setQuery(t.value)}
              aria-label="Cari sesi menurut nama atau workspace"
              placeholder="Cari nama agen atau workspace…"
              className="w-full pl-8 pr-2.5 py-2 rounded-lg hq-surface-recessed border border-hq-gunmetal/65 text-[12.5px] text-hq-platinum placeholder:text-hq-muted/80 focus:outline-none focus:border-hq-gold-primary"
            />
          </div>
          <div role="group" aria-label="Saring sesi" className="flex flex-wrap gap-1">
            {FILTERS.map((f) => (
              <button
                key={f.id}
                type="button"
                aria-pressed={filter === f.id}
                onClick={() => setFilter(f.id)}
                className={`px-2 py-1 rounded-md border text-[11px] font-medium cursor-pointer ${
                  filter === f.id ? 'border-hq-gold-primary/70 bg-[#2A2213] text-hq-gold-primary' : 'border-transparent bg-[#122232] text-hq-muted hover:text-hq-platinum'
                }`}
              >
                {f.label} <span className="font-mono">{found.filter((r) => !f.groups || f.groups.includes(r.group)).length}</span>
              </button>
            ))}
          </div>
        </div>
        <ul className="flex-1 min-h-0 overflow-y-auto p-2 space-y-1">
          {shown.map(({ session, asking }) => {
            const at = slots.indexOf(session.id);
            return (
              <li key={session.id}>
                <button
                  type="button"
                  data-pick={session.id}
                  onClick={() => onChoose(session.id)}
                  className="w-full flex items-center gap-2.5 rounded-lg border border-hq-gunmetal/45 bg-[#0F1D2C] hover:border-hq-gold-primary/70 px-2.5 py-2 text-left cursor-pointer"
                >
                  <AgentAvatar sessionId={session.id} />
                  <span className="min-w-0 flex-1">
                    <span className="flex items-center gap-1.5 min-w-0">
                      <span className="truncate text-[12.5px] font-semibold text-hq-platinum">{session.agentName}</span>
                      <SessionBadgeMark badge={session.stateBadge} />
                    </span>
                    <span className="block truncate text-[11px] text-hq-muted">
                      {session.project} · {session.runtime?.control.execution ?? session.statusLabel ?? session.status}
                    </span>
                  </span>
                  {asking > 0 && (
                    <span className="inline-flex items-center gap-1 text-[11px] font-semibold text-hq-gold-primary shrink-0">
                      <Bell aria-hidden="true" className="w-3.5 h-3.5" />
                      {asking}
                      <span className="sr-only"> perlu Anda</span>
                    </span>
                  )}
                  {at >= 0 && <span className="shrink-0 text-[10.5px] font-mono text-hq-muted">di panel {at + 1}</span>}
                </button>
              </li>
            );
          })}
          {shown.length === 0 && (
            <li className="py-8 text-center text-[12.5px] text-hq-muted">
              {sessions.length === 0 ? 'Belum ada sesi. Buat sesi dari Comms atau Office.' : 'Tidak ada sesi yang cocok.'}
            </li>
          )}
          {hasMore && (
            <li>
              <button type="button" onClick={onLoadMore} className="w-full rounded-lg border border-hq-gunmetal/55 px-3 py-1.5 text-[12px] text-hq-platinum hover:bg-hq-steel cursor-pointer">
                Muat sesi lainnya
              </button>
            </li>
          )}
        </ul>
      </div>
    </div>
  );
}
