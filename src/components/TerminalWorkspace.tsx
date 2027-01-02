// E05 batch 5.3: the Terminal view: which session and attempt, and the console of that one. It only
// reads: choosing here selects what is shown, and starts nothing.

import { useCallback, useEffect, useRef, useState } from 'react';
import { Lock, Search, SquareTerminal } from 'lucide-react';
import type { ServerSession } from '../lib/api';
import type { AgentSession } from '../types/agentHq';
import { GROUP_LABEL, matchesSession, sessionGroup, type SessionGroup } from '../lib/commsList';
import { getUnresolvedRequestsForSession } from '../lib/attention';
import { followAttempt, newerAttempt, shellBusy, type AttemptPick, type TerminalPrefs } from '../lib/terminal';
import type { AttentionRequest } from '../types/agentHq';
import { AgentAvatar } from './AgentAvatar';
import TerminalConsole from './TerminalConsole';

interface Props {
  sessions: AgentSession[];
  records: ServerSession[];
  attentionRequests: AttentionRequest[];
  activeSessionId: string;
  onSelectSession: (sessionId: string) => void;
  prefs: TerminalPrefs;
  onPrefs: (next: TerminalPrefs) => void;
  hasMore: boolean;
  onLoadMore: () => void;
  /** Grows when the server says that what this account may see has changed. */
  access: number;
}

const DOT: Record<SessionGroup, string> = {
  needs: 'bg-hq-gold-primary',
  working: 'bg-hq-green',
  queued: 'border border-hq-platinum',
  done: 'bg-hq-muted',
  problem: 'bg-hq-red',
};
const FILTERS: (SessionGroup | 'all')[] = ['all', 'needs', 'working', 'queued', 'done', 'problem'];

function ShellMark() {
  return (
    <span data-shell-busy className="inline-flex items-center gap-1 shrink-0 text-hq-green" title="Perintah shell sedang berjalan">
      <SquareTerminal aria-hidden="true" className="w-3 h-3" />
      <span className="sr-only">Perintah shell sedang berjalan</span>
      <span aria-hidden="true" className="w-1.5 h-1.5 rounded-full bg-hq-green motion-safe:animate-pulse" />
    </span>
  );
}

export default function TerminalWorkspace({
  sessions, records, attentionRequests, activeSessionId, onSelectSession, prefs, onPrefs, hasMore, onLoadMore, access,
}: Props) {
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<SessionGroup | 'all'>('all');
  const [maximized, setMaximized] = useState(false);
  /** The attempt held per session; none = the latest, also when a new one starts. */
  const [picked, setPicked] = useState<Record<string, AttemptPick>>({});
  /** The latest attempt of the session on screen when it was last drawn. */
  const [seen, setSeen] = useState({ session: '', latest: '' });
  const reading = useRef(false);
  const onReading = useCallback((now: boolean) => {
    reading.current = now;
  }, []);

  const byId = new Map(records.map((r) => [r.id, r]));
  const rows = sessions
    .filter((s) => s.runtime && byId.has(s.id))
    .map((session) => {
      const record = byId.get(session.id)!;
      return {
        session,
        record,
        group: sessionGroup(session, getUnresolvedRequestsForSession(attentionRequests, session.id).length),
        busy: shellBusy(record),
      };
    });
  const found = rows.filter((r) => matchesSession(r.session, query));
  const shown = found.filter((r) => filter === 'all' || r.group === filter);
  const active = rows.find((r) => r.session.id === activeSessionId);

  const attempts = active
    ? active.record.attempts?.length
      ? active.record.attempts
      : active.record.attempt
        ? [active.record.attempt]
        : []
    : [];
  const shownSession = active?.session.id ?? '';
  const latest = attempts[attempts.length - 1]?.attempt_id ?? '';
  const pick = active ? picked[shownSession] : undefined;
  // Settled while drawing, so that the console of the old attempt is never taken down first.
  if (active && latest && (seen.session !== shownSession || seen.latest !== latest)) {
    const held = followAttempt(seen.session === shownSession ? seen.latest : undefined, latest, pick, reading.current);
    if (held && held !== pick) setPicked((prev) => ({ ...prev, [shownSession]: held }));
    setSeen({ session: shownSession, latest });
  }
  const at = pick ? attempts.findIndex((a) => a.attempt_id === pick.attempt) : -1;
  const index = at >= 0 ? at : attempts.length - 1;
  const attempt = attempts[index];
  const choose = (attemptId: string) => {
    if (!active) return;
    setPicked((prev) => {
      const next = { ...prev };
      if (attemptId === latest) delete next[shownSession];
      else next[shownSession] = { attempt: attemptId, newest: latest };
      return next;
    });
  };

  useEffect(() => {
    if (!maximized) return;
    const out = (e: KeyboardEvent) => {
      const { key: pressed } = e;
      if (pressed === 'Escape' && !e.defaultPrevented) setMaximized(false);
    };
    window.addEventListener('keydown', out);
    return () => window.removeEventListener('keydown', out);
  }, [maximized]);

  const sidebar = prefs.sidebar && !maximized;

  return (
    <div data-terminal-workspace className="flex-1 min-h-0 flex overflow-hidden">
      {sidebar && (
        <aside data-terminal-sessions className="max-md:hidden w-[232px] xl:w-[280px] bg-[#0B1622] border-r border-hq-gunmetal/55 flex flex-col shrink-0 min-h-0">
          <div className="px-3 pt-3 pb-2.5 border-b border-hq-gunmetal/45 space-y-2 shrink-0">
            <h2 className="font-display text-[12px] font-bold uppercase tracking-[0.08em] text-hq-platinum">
              Sesi <span className="font-mono font-normal text-hq-muted">{rows.length}</span>
            </h2>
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
              {FILTERS.map((name) => (
                <button
                  key={name}
                  type="button"
                  aria-pressed={filter === name}
                  onClick={() => setFilter(name)}
                  className={`px-2 py-0.5 rounded-md text-[11px] font-medium whitespace-nowrap cursor-pointer border ${
                    filter === name
                      ? 'bg-gradient-to-b from-[#2A2416] to-[#1A160E] border-hq-gold-warm/80 text-hq-gold-primary'
                      : 'bg-[#0F1E2D] border-transparent text-hq-platinum/80 hover:text-hq-platinum'
                  }`}
                >
                  {name === 'all' ? 'Semua' : GROUP_LABEL[name]}{' '}
                  <span className="font-mono tabular-nums">{name === 'all' ? found.length : found.filter((r) => r.group === name).length}</span>
                </button>
              ))}
            </div>
          </div>
          <ul className="flex-1 min-h-0 overflow-y-auto p-2 space-y-1.5">
            {shown.length === 0 && <li className="py-8 text-center text-[12px] text-hq-muted">Tidak ada sesi yang cocok.</li>}
            {shown.map(({ session, group, busy }) => {
              const selected = session.id === activeSessionId;
              return (
                <li key={session.id}>
                  <button
                    type="button"
                    data-terminal-row={session.id}
                    aria-current={selected ? 'true' : undefined}
                    onClick={() => onSelectSession(session.id)}
                    className={`w-full text-left px-2 py-1.5 rounded-lg border flex items-center gap-2 cursor-pointer ${
                      selected
                        ? 'bg-gradient-to-b from-[#2A2213] to-[#1A150B] border-hq-gold-warm'
                        : 'bg-[#0F1E2D] border-hq-gunmetal/50 hover:bg-[#16293B]'
                    }`}
                  >
                    <AgentAvatar sessionId={session.id} size={30} />
                    <span className="min-w-0 flex-1">
                      <span className="flex items-center gap-1.5 min-w-0">
                        <span className="text-[12.5px] font-semibold text-hq-platinum truncate">{session.agentName}</span>
                        {busy && <ShellMark />}
                      </span>
                      <span className="flex items-center gap-1.5 text-[10.5px] font-mono min-w-0">
                        <span aria-hidden="true" className={`w-2 h-2 rounded-full shrink-0 ${DOT[group]}`} />
                        <span data-row-status className="truncate text-hq-platinum">{session.statusLabel ?? GROUP_LABEL[group]}</span>
                      </span>
                      <span className="block truncate text-[10.5px] font-mono text-hq-muted">{session.project}</span>
                    </span>
                  </button>
                </li>
              );
            })}
            {hasMore && (
              <li>
                <button type="button" onClick={onLoadMore} className="w-full py-1.5 text-[11.5px] text-hq-muted hover:text-hq-gold-primary cursor-pointer">
                  Muat sesi lebih lama
                </button>
              </li>
            )}
          </ul>
        </aside>
      )}

      <div className="flex-1 min-w-0 min-h-0 flex flex-col bg-hq-deep">
        <header className={`shrink-0 flex items-center gap-2 px-2.5 py-1.5 border-b border-hq-gunmetal/55 hq-surface-header ${maximized ? 'hidden' : ''}`}>
          {active && <span className="max-md:hidden"><AgentAvatar sessionId={active.session.id} size={34} /></span>}
          <div className="min-w-0 flex-1">
            {/* On a phone the list is this one line. */}
            <select
              aria-label="Pilih sesi"
              value={active?.session.id ?? ''}
              onChange={({ target }) => onSelectSession(target.value)}
              className="md:hidden w-full rounded-md bg-[#0F1E2D] border border-hq-gunmetal/65 px-2 py-1 text-[12.5px] text-hq-platinum"
            >
              {!active && <option value="">Pilih sesi…</option>}
              {rows.map(({ session, busy }) => (
                <option key={session.id} value={session.id}>
                  {session.agentName} · {session.statusLabel ?? session.status}
                  {busy ? ' · shell aktif' : ''}
                </option>
              ))}
            </select>
            <h2 className="max-md:hidden flex items-center gap-1.5 font-display text-[14px] font-bold text-hq-platinum">
              <span className="truncate">{active ? active.session.agentName : 'Terminal'}</span>
              {active?.busy && <ShellMark />}
            </h2>
            {active && (
              <p className="mt-0.5 flex items-center gap-1.5 text-[11px] font-mono text-hq-muted min-w-0 whitespace-nowrap">
                <span className="truncate" title={active.session.project}>{active.session.project}</span>
                <span aria-hidden="true">·</span>
                <span data-header-status className="text-hq-platinum">{active.session.statusLabel ?? active.session.status}</span>
                <span aria-hidden="true" className="max-lg:hidden">·</span>
                <span className="max-lg:hidden truncate">
                  {active.record.runtime}
                  {active.record.model ? ` · ${active.record.model}` : ''}
                </span>
              </p>
            )}
          </div>
          {attempts.length > 0 && (
            <select
              aria-label="Pilih attempt"
              value={attempt?.attempt_id}
              onChange={({ target }) => choose(target.value)}
              className="shrink-0 max-w-[40%] rounded-md bg-[#0F1E2D] border border-hq-gunmetal/65 px-2 py-1 text-[12px] text-hq-platinum"
            >
              {attempts.map((a) => (
                <option key={a.attempt_id} value={a.attempt_id}>
                  Attempt {a.attempt_no}
                  {a.attempt_no === attempts[attempts.length - 1].attempt_no ? ' (terbaru)' : ''}
                </option>
              ))}
            </select>
          )}
          <span data-read-only className="shrink-0 inline-flex items-center gap-1 rounded-full border border-hq-gold-warm/70 px-2 py-0.5 text-[10.5px] font-semibold uppercase tracking-wide text-hq-gold-primary">
            <Lock aria-hidden="true" className="w-3 h-3" />
            <span className="max-sm:sr-only">Hanya baca</span>
          </span>
          {active && (
            <details className="relative shrink-0 max-sm:hidden">
              <summary className="cursor-pointer rounded-md px-2 py-1 text-[11.5px] text-hq-muted hover:text-hq-platinum">Detail</summary>
              <dl className="absolute right-0 top-full z-30 mt-1 w-80 rounded-lg border border-hq-gunmetal/85 bg-[#0E1C2B] p-3 text-[11px] font-mono shadow-2xl space-y-1.5">
                {[
                  ['Sesi', active.session.id],
                  ['Attempt', attempt?.attempt_id ?? '—'],
                  ['Eksekutor', attempt?.executor_session_id ?? '—'],
                  ['Sesi native', active.record.native_session_id ?? '—'],
                ].map(([term, value]) => (
                  <div key={term}>
                    <dt className="text-hq-muted">{term}</dt>
                    <dd className="break-all text-hq-platinum select-all">{value}</dd>
                  </div>
                ))}
              </dl>
            </details>
          )}
        </header>

        {active && attempt && newerAttempt(pick, latest) && (
          <div role="status" data-terminal-newer className="shrink-0 flex items-center gap-2 px-3 py-1 border-b border-hq-gold-warm/60 bg-[#1A160E] text-[11.5px] text-hq-gold-primary">
            <span className="min-w-0 truncate">Attempt {attempts[attempts.length - 1].attempt_no} sudah dimulai.</span>
            <button type="button" onClick={() => choose(latest)} className="shrink-0 rounded-md border border-hq-gold-warm px-2 py-0.5 font-medium cursor-pointer hover:bg-hq-steel">
              Buka attempt terbaru
            </button>
          </div>
        )}
        {active && attempt ? (
          <TerminalConsole
            key={`${active.session.id}/${attempt.attempt_id}`}
            sessionId={active.session.id}
            attemptId={attempt.attempt_id}
            font={prefs.font}
            onFont={(font) => onPrefs({ ...prefs, font })}
            sidebar={prefs.sidebar}
            onToggleSidebar={() => onPrefs({ ...prefs, sidebar: !prefs.sidebar })}
            maximized={maximized}
            onToggleMaximized={() => setMaximized((m) => !m)}
            onPreviousAttempt={index > 0 ? () => choose(attempts[index - 1].attempt_id) : null}
            onReading={onReading}
            access={access}
          />
        ) : (
          <div data-terminal-none className="flex-1 flex flex-col items-center justify-center gap-2 bg-[#05090F] px-6 text-center text-[12.5px] text-hq-muted">
            <SquareTerminal aria-hidden="true" className="w-7 h-7 text-hq-gunmetal" />
            {rows.length === 0 ? (
              <p>Belum ada sesi. Terminal menampilkan keluaran sesi yang sudah berjalan.</p>
            ) : active ? (
              <p>Sesi ini belum punya attempt.</p>
            ) : (
              <p>Pilih sesi untuk melihat keluarannya.</p>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
