// The sessions of the Communication workspace: searchable, filtered by state, one row each.
import { useState } from 'react';
import { Bell, ListOrdered, PanelLeftClose, Search } from 'lucide-react';
import type { AgentSession, AttentionRequest } from '../types/agentHq';
import { OWN_LINE } from '../lib/queue';
import { getUnresolvedRequestsForSession } from '../lib/attention';
import { GROUP_LABEL, matchesSession, sessionGroup, type SessionGroup } from '../lib/commsList';
import { SessionBadgeMark } from './SessionBadgeMark';

interface Props {
  sessions: AgentSession[];
  activeSessionId: string;
  attentionRequests: AttentionRequest[];
  onSelectSession: (sessionId: string) => void;
  onCollapse: () => void;
}

const DOT: Record<SessionGroup, string> = {
  needs: 'bg-hq-gold-primary',
  working: 'bg-hq-green',
  queued: 'border border-hq-platinum',
  done: 'bg-hq-muted',
  problem: 'bg-hq-red',
};

export function CommsSessionList({ sessions, activeSessionId, attentionRequests, onSelectSession, onCollapse }: Props) {
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<SessionGroup | 'all'>('all');
  const rows = sessions.map((session) => {
    const asking = getUnresolvedRequestsForSession(attentionRequests, session.id).length;
    return { session, asking, group: sessionGroup(session, asking) };
  });
  const found = rows.filter((r) => matchesSession(r.session, query));
  // What asks for a human comes first; otherwise the order of the server stays.
  const shown = found
    .filter((r) => filter === 'all' || r.group === filter)
    .sort((a, b) => Number(b.group === 'needs') - Number(a.group === 'needs'));
  const filters: (SessionGroup | 'all')[] = ['all', 'needs', 'working', 'queued', 'done', 'problem'];

  return (
    <aside data-session-list className="w-full md:w-[264px] xl:w-[300px] bg-[#0B1622] md:border-r border-hq-gunmetal/55 flex flex-col shrink-0 min-h-0">
      <div className="px-3 pt-3 pb-2.5 border-b border-hq-gunmetal/45 space-y-2 shrink-0">
        <div className="flex items-center justify-between gap-2">
          <h2 className="font-display text-[12px] font-bold uppercase tracking-[0.08em] text-hq-platinum">
            Sesi <span className="font-mono font-normal text-hq-muted">{sessions.length}</span>
          </h2>
          <button
            type="button"
            onClick={onCollapse}
            aria-label="Tutup daftar sesi"
            title="Tutup daftar sesi"
            className="p-1.5 rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel cursor-pointer"
          >
            <PanelLeftClose className="w-4 h-4" />
          </button>
        </div>
        <div className="relative">
          <Search aria-hidden="true" className="w-3.5 h-3.5 text-hq-muted absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
          <input
            type="search"
            value={query}
            onChange={({ target }) => setQuery(target.value)}
            aria-label="Cari sesi"
            placeholder="Cari sesi…"
            className="w-full pl-8 pr-2.5 py-1.5 rounded-lg hq-surface-recessed border border-hq-gunmetal/65 text-[12px] text-hq-platinum placeholder:text-hq-muted/80 focus:outline-none focus:border-hq-gold-primary"
          />
        </div>
        <div role="group" aria-label="Saring menurut status" className="flex flex-wrap gap-1">
          {filters.map((key) => {
            const count = key === 'all' ? found.length : found.filter((r) => r.group === key).length;
            return (
              <button
                key={key}
                type="button"
                aria-pressed={filter === key}
                onClick={() => setFilter(key)}
                className={`px-2 py-0.5 rounded-md text-[11px] font-medium whitespace-nowrap cursor-pointer border ${
                  filter === key
                    ? 'bg-gradient-to-b from-[#2A2416] to-[#1A160E] border-hq-gold-warm/80 text-hq-gold-primary'
                    : 'bg-[#0F1E2D] border-transparent text-hq-platinum/80 hover:text-hq-platinum'
                }`}
              >
                {key === 'all' ? 'Semua' : GROUP_LABEL[key]} <span className="font-mono tabular-nums">{count}</span>
              </button>
            );
          })}
        </div>
      </div>

      <ul className="flex-1 min-h-0 overflow-y-auto p-2 space-y-1.5">
        {shown.length === 0 && <li className="py-8 text-center text-[12px] text-hq-muted">Tidak ada sesi yang cocok.</li>}
        {shown.map(({ session, asking, group }) => {
          const selected = session.id === activeSessionId;
          const queue = session.runtime?.queue;
          return (
            <li key={session.id}>
              <button
                type="button"
                data-session-row={session.id}
                aria-current={selected ? 'true' : undefined}
                onClick={() => onSelectSession(session.id)}
                className={`w-full text-left px-2.5 py-2 rounded-lg border space-y-1 cursor-pointer ${
                  selected
                    ? 'bg-gradient-to-b from-[#2A2213] to-[#1A150B] border-hq-gold-warm'
                    : 'bg-[#0F1E2D] border-hq-gunmetal/50 hover:bg-[#16293B]'
                }`}
              >
                <span className="flex items-center justify-between gap-2">
                  <span className="flex items-center gap-1.5 min-w-0">
                    <span aria-hidden="true" className={`w-2 h-2 rounded-full shrink-0 ${DOT[group]}`} />
                    <span className="text-[12.5px] font-semibold text-hq-platinum truncate">{session.agentName}</span>
                    {/* LIVE only for a process the Executor proves; old data says it is old. */}
                    <SessionBadgeMark
                      badge={
                        session.stateBadge
                          ? ['LIVE', 'DATA LAMA', 'TERPUTUS'].includes(session.stateBadge.label)
                            ? session.stateBadge
                            : undefined
                          : session.status === 'live'
                            ? { label: 'LIVE', tone: 'live' }
                            : undefined
                      }
                    />
                  </span>
                  <span className="text-[10.5px] font-mono text-hq-muted whitespace-nowrap">{session.lastActivityAt}</span>
                </span>
                <span className="flex items-center justify-between gap-2 text-[10.5px] font-mono">
                  <span className="truncate text-hq-muted">{session.project}</span>
                  <span data-row-status className="whitespace-nowrap text-hq-platinum">
                    {session.statusLabel ?? GROUP_LABEL[group]}
                  </span>
                </span>
                <span className="block text-[11.5px] leading-snug text-hq-platinum/80 line-clamp-2 break-words">
                  {session.lastActivitySummary}
                </span>
                {(asking > 0 || queue) && (
                  <span className="flex flex-wrap items-center gap-1.5 text-[10.5px] font-mono">
                    {asking > 0 && (
                      <span data-row-attention className="inline-flex items-center gap-1 px-1.5 rounded-full bg-[#C0392B] text-white font-bold">
                        <Bell aria-hidden="true" className="w-3 h-3" />
                        {asking} perlu Anda
                      </span>
                    )}
                    {queue && (
                      <span data-row-queue className="inline-flex items-center gap-1 px-1.5 rounded-full border border-hq-gunmetal text-hq-platinum">
                        <ListOrdered aria-hidden="true" className="w-3 h-3" />
                        {queue.position ? `${OWN_LINE}: ${queue.position}` : 'Dalam antrean'}
                      </span>
                    )}
                  </span>
                )}
              </button>
            </li>
          );
        })}
      </ul>
    </aside>
  );
}
