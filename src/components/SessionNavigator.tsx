import { useState } from 'react';
import {
  Search,
  Clock,
  AlertCircle,
  Link2Off,
  Plus,
  Minus,
  PanelLeftClose,
  Building,
} from 'lucide-react';
import { AgentSession, AttentionRequest } from '../types/agentHq';
import { AgentAvatar } from './ui/IndustrialPrimitives';
import { getUnresolvedRequestsForSession } from '../lib/attention';

interface SessionNavigatorProps {
  sessions: AgentSession[];
  activeSessionId: string;
  attentionRequests: AttentionRequest[];
  onSelectSession: (sessionId: string) => void;
  openSessionIds?: string[];
  onAddSessionToWorkspace?: (sessionId: string) => void;
  onRemoveSessionFromWorkspace?: (sessionId: string) => void;
  onOpenAddSessionPicker?: () => void;
  onOpenOrganization?: () => void;
  onCollapse?: () => void;
}

type SessionFilter = 'all' | 'attention' | 'active' | 'history';

function getObservedStatusMeta(status: AgentSession['status'], badge?: AgentSession['stateBadge']): {
  label: string;
  dotClass: string;
  textClass: string;
} {
  if (badge?.label === 'DATA LAMA') return { label: 'Data lama', dotClass: 'bg-hq-muted', textClass: 'text-hq-gold-warm' };
  switch (status) {
    case 'needs-you':
      return {
        label: 'Needs you',
        dotClass: 'bg-hq-gold-primary',
        textClass: 'text-hq-gold-primary',
      };
    case 'live':
      return {
        label: 'LIVE',
        dotClass: 'bg-hq-green',
        textClass: 'text-hq-green',
      };
    case 'queued':
      return {
        label: 'Antre',
        dotClass: 'border border-hq-platinum',
        textClass: 'text-hq-platinum',
      };
    case 'idle':
      return {
        label: 'Diam',
        dotClass: 'bg-hq-muted',
        textClass: 'text-hq-platinum',
      };
    case 'historical':
      return {
        label: 'Riwayat',
        dotClass: 'bg-hq-muted/60',
        textClass: 'text-hq-muted',
      };
    case 'disconnected':
      return {
        label: 'Terputus',
        dotClass: 'bg-hq-red',
        textClass: 'text-hq-red',
      };
  }
}

export function SessionNavigator({
  sessions,
  activeSessionId,
  attentionRequests,
  onSelectSession,
  openSessionIds,
  onAddSessionToWorkspace,
  onRemoveSessionFromWorkspace,
  onOpenAddSessionPicker,
  onOpenOrganization,
  onCollapse,
}: SessionNavigatorProps) {
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<SessionFilter>('all');
  const isWorkspaceNavigator = Boolean(onAddSessionToWorkspace || onRemoveSessionFromWorkspace);

  const getPendingCount = (sessionId: string) =>
    getUnresolvedRequestsForSession(attentionRequests, sessionId).length;

  const isHistoricalOrDisconnected = (s: AgentSession) =>
    s.status === 'historical' || s.status === 'disconnected';

  const matchesQuery = (s: AgentSession) => {
    const q = query.trim().toLowerCase();
    if (!q) return true;
    return (
      s.id.toLowerCase().includes(q) ||
      (s.agentName ?? '').toLowerCase().includes(q) ||
      s.project.toLowerCase().includes(q) ||
      s.sessionMeta.branch.toLowerCase().includes(q) ||
      (s.lastActivitySummary ?? '').toLowerCase().includes(q)
    );
  };

  const filteredSessions = sessions.filter((s) => {
    if (!matchesQuery(s)) return false;
    const pending = getPendingCount(s.id);
    if (filter === 'attention') return pending > 0 || s.status === 'needs-you';
    if (filter === 'active') return !isHistoricalOrDisconnected(s);
    if (filter === 'history') return isHistoricalOrDisconnected(s);
    return true;
  });

  const attentionSessions = filteredSessions.filter(
    (s) => !isHistoricalOrDisconnected(s) && (getPendingCount(s.id) > 0 || s.status === 'needs-you')
  );
  const activeSessions = filteredSessions.filter(
    (s) => !isHistoricalOrDisconnected(s) && getPendingCount(s.id) === 0 && s.status !== 'needs-you'
  );
  const historicalSessions = filteredSessions.filter((s) => isHistoricalOrDisconnected(s));

  const totalAttentionSessions = sessions.filter(
    (s) => !isHistoricalOrDisconnected(s) && (getPendingCount(s.id) > 0 || s.status === 'needs-you')
  ).length;

  const renderSessionRow = (s: AgentSession) => {
    const isSelected = s.id === activeSessionId;
    const isOpenInWorkspace = openSessionIds ? openSessionIds.includes(s.id) : false;
    const pendingCount = getPendingCount(s.id);
    const statusMeta = getObservedStatusMeta(s.status, s.stateBadge);
    const isLinkedAgent = Boolean(s.runtime || (s.agentId && s.agentName));
    const isOffline = isHistoricalOrDisconnected(s);

    return (
      <div
        key={s.id}
        role="button"
        tabIndex={0}
        onClick={() => onSelectSession(s.id)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            onSelectSession(s.id);
          }
        }}
        className={`w-full text-left p-2.5 rounded-lg border transition-all duration-150 cursor-pointer space-y-1.5 ${
          isSelected
            ? 'bg-gradient-to-b from-[#2A2213] to-[#1A150B] border-hq-gold-warm shadow-[inset_0_1px_0_rgba(255,200,61,0.16)]'
            : isOpenInWorkspace
            ? 'bg-[#132334] border-hq-gunmetal/85 hover:border-hq-muted'
            : 'bg-[#0F1E2D] border-hq-gunmetal/50 hover:bg-[#16293B] hover:border-hq-gunmetal'
        }`}
      >
        <div className="flex items-start justify-between gap-2">
          <div className="flex items-start gap-2.5 min-w-0">
            <div className="mt-0.5">
              <AgentAvatar
                agentName={s.agentName}
                isLinked={isLinkedAgent}
                status={s.status}
                selected={isSelected}
              />
            </div>

            <div className="min-w-0">
              <div className="flex items-center gap-1.5 min-w-0">
                <span className="text-[12.5px] font-semibold text-hq-platinum truncate">
                  {isLinkedAgent ? `${s.agentName} · ${s.project}` : `Session ${s.id.slice(0, 8)}`}
                </span>
              </div>
              <div className="flex items-center gap-1.5 text-[10.5px] font-mono text-hq-muted mt-0.5">
                <span className="truncate">{s.id.slice(0, 8)}</span>
                <span aria-hidden="true">·</span>
                <span className="truncate">{s.runtimeProvider}</span>
                {!isLinkedAgent && (
                  <>
                    <span aria-hidden="true">·</span>
                    <span className="inline-flex items-center gap-1">
                      <Link2Off className="w-2.5 h-2.5" />
                      Unlinked
                    </span>
                  </>
                )}
              </div>
            </div>
          </div>

          <div className="flex flex-col items-end gap-1 shrink-0">
            <span className="text-[10.5px] font-mono text-hq-muted whitespace-nowrap">
              {s.lastActivityAt}
            </span>
            {pendingCount > 0 && (
              <span className="inline-flex items-center justify-center min-w-[18px] h-[18px] px-1 rounded-full bg-[#D9483B] text-white text-[10.5px] font-mono font-bold tabular-nums shadow-sm">
                {pendingCount}
              </span>
            )}
          </div>
        </div>

        <div className="flex items-center justify-between gap-2 text-[11px] pl-10.5">
          <span className={`truncate ${isOffline ? 'text-hq-muted' : 'text-hq-platinum/85'}`}>
            {s.lastActivitySummary ?? s.workingLabel ?? 'Observed runtime session'}
          </span>
          <span
            className={`inline-flex items-center gap-1 font-mono text-[10px] shrink-0 ${statusMeta.textClass}`}
          >
            <span className={`w-1.5 h-1.5 rounded-full ${statusMeta.dotClass}`} />
            <span>{statusMeta.label}</span>
          </span>
        </div>

        {isWorkspaceNavigator && (
          <div className="flex items-center justify-between gap-2 pt-1 pl-10.5 border-t border-hq-gunmetal/35">
            <span className="text-[10px] font-mono text-hq-muted">
              {isOpenInWorkspace ? (
                <span className="text-hq-gold-warm">Open in workspace</span>
              ) : (
                <span>Not in grid</span>
              )}
            </span>
            {isOpenInWorkspace && onRemoveSessionFromWorkspace ? (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onRemoveSessionFromWorkspace(s.id);
                }}
                className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-hq-steel hover:bg-hq-elevated border border-hq-gunmetal/70 text-[10.5px] font-medium text-hq-platinum hover:text-white cursor-pointer transition-colors"
                title="Remove panel from workspace without closing the underlying session"
              >
                <Minus className="w-3 h-3" />
                <span>Remove</span>
              </button>
            ) : !isOpenInWorkspace && onAddSessionToWorkspace ? (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onAddSessionToWorkspace(s.id);
                }}
                className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-gradient-to-b from-[#2A2416] to-[#1A160E] hover:border-hq-gold-primary border border-hq-gold-warm/70 text-[10.5px] font-medium text-hq-gold-primary cursor-pointer transition-colors"
              >
                <Plus className="w-3 h-3" />
                <span>Add to grid</span>
              </button>
            ) : null}
          </div>
        )}
      </div>
    );
  };

  return (
    <aside className="w-full md:w-[300px] xl:w-[324px] bg-[#0B1622] border-b md:border-b-0 md:border-r border-hq-gunmetal/55 flex flex-col shrink-0 min-h-0 max-h-[280px] md:max-h-none">
      {/* Navigator Header */}
      <div className="px-3.5 pt-3.5 pb-2.5 border-b border-hq-gunmetal/45 space-y-2.5 shrink-0">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <h2 className="font-display text-[12px] font-bold uppercase tracking-[0.08em] text-hq-platinum truncate">
              Session Navigator
            </h2>
            <span className="text-[11px] font-mono text-hq-muted tabular-nums shrink-0">
              {sessions.length}
            </span>
          </div>
          <div className="flex items-center gap-1 shrink-0">
            {onOpenAddSessionPicker && (
              <button
                type="button"
                onClick={onOpenAddSessionPicker}
                title="Add Session to Workspace"
                className="inline-flex items-center gap-1 px-2 py-1 rounded-md bg-gradient-to-b from-[#2A2416] to-[#1A160E] hover:border-hq-gold-primary border border-hq-gold-warm/75 text-[10.5px] font-semibold text-hq-gold-primary cursor-pointer transition-colors"
              >
                <Plus className="w-3 h-3" />
                <span>Add</span>
              </button>
            )}
            {onCollapse && (
              <button
                type="button"
                onClick={onCollapse}
                aria-label="Collapse Session Navigator"
                title="Collapse Session Navigator"
                className="p-1 rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel transition-colors cursor-pointer"
              >
                <PanelLeftClose className="w-4 h-4" />
              </button>
            )}
          </div>
        </div>

        {/* Search Input */}
        <div className="relative">
          <Search className="w-3.5 h-3.5 text-hq-muted absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search sessions, agents, branches..."
            className="w-full pl-8 pr-2.5 py-1.5 rounded-lg hq-surface-recessed border border-hq-gunmetal/65 text-[12px] text-hq-platinum placeholder:text-hq-muted/60 focus:outline-none focus:border-hq-gold-primary"
          />
        </div>

        {/* Status Filter Strip */}
        <div className="flex items-center gap-1 overflow-x-auto">
          {(
            [
              ['all', 'All'],
              ['attention', `Attention (${totalAttentionSessions})`],
              ['active', 'Active'],
              ['history', 'History'],
            ] as [SessionFilter, string][]
          ).map(([key, label]) => (
            <button
              key={key}
              type="button"
              onClick={() => setFilter(key)}
              className={`px-2 py-1 rounded-md text-[11px] font-medium whitespace-nowrap cursor-pointer border transition-colors ${
                filter === key
                  ? 'bg-gradient-to-b from-[#2A2416] to-[#1A160E] border-hq-gold-warm/80 text-hq-gold-primary'
                  : 'bg-[#0F1E2D] border-transparent text-hq-muted hover:text-hq-platinum'
              }`}
            >
              {label}
            </button>
          ))}
        </div>
      </div>

      {/* Grouped Session List */}
      <div className="flex-1 min-h-0 overflow-y-auto p-3 space-y-4">
        {filteredSessions.length === 0 ? (
          <div className="py-8 px-3 text-center space-y-1.5">
            <AlertCircle className="w-5 h-5 text-hq-muted mx-auto" />
            <div className="text-[12px] font-medium text-hq-platinum">No matching sessions</div>
            <p className="text-[11px] text-hq-muted">
              Adjust your search query or status filter.
            </p>
          </div>
        ) : (
          <>
            {attentionSessions.length > 0 && (
              <div className="space-y-2">
                <div className="flex items-center justify-between text-[10.5px] font-display font-semibold uppercase tracking-wider text-hq-gold-primary">
                  <span>Requiring Attention</span>
                  <span className="font-mono tabular-nums">{attentionSessions.length}</span>
                </div>
                <div className="space-y-1.5">{attentionSessions.map(renderSessionRow)}</div>
              </div>
            )}

            {activeSessions.length > 0 && (
              <div className="space-y-2">
                <div className="flex items-center justify-between text-[10.5px] font-display font-semibold uppercase tracking-wider text-hq-muted">
                  <span>Active Sessions</span>
                  <span className="font-mono tabular-nums">{activeSessions.length}</span>
                </div>
                <div className="space-y-1.5">{activeSessions.map(renderSessionRow)}</div>
              </div>
            )}

            {historicalSessions.length > 0 && (
              <div className="space-y-2">
                <div className="flex items-center justify-between text-[10.5px] font-display font-semibold uppercase tracking-wider text-hq-muted/75">
                  <span className="inline-flex items-center gap-1">
                    <Clock className="w-3 h-3" />
                    Historical & Disconnected
                  </span>
                  <span className="font-mono tabular-nums">{historicalSessions.length}</span>
                </div>
                <div className="space-y-1.5">{historicalSessions.map(renderSessionRow)}</div>
              </div>
            )}
          </>
        )}
      </div>

      {onOpenOrganization && (
        <div className="px-3 py-2.5 border-t border-hq-gunmetal/45 bg-hq-deep shrink-0">
          <button
            type="button"
            onClick={onOpenOrganization}
            className="w-full px-2.5 py-1.5 rounded-lg bg-[#122232] hover:bg-hq-steel border border-hq-gunmetal/65 text-[11.5px] font-medium text-hq-platinum hover:text-hq-gold-primary flex items-center justify-between gap-2 transition-colors cursor-pointer"
          >
            <span className="inline-flex items-center gap-1.5">
              <Building className="w-3.5 h-3.5 text-hq-gold-warm" />
              <span>Register Agents in Organization</span>
            </span>
            <span className="text-[10.5px] font-mono text-hq-muted">→</span>
          </button>
        </div>
      )}
    </aside>
  );
}
