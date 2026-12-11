import { useState } from 'react';
import { ArrowRight, Building2, Cpu, Link2Off, Shield, Terminal, Users } from 'lucide-react';
import { AgentSession, AttentionRequest, RoomId } from '../types/agentHq';
import { getRequestTypeMeta, RequestStatusIndicator } from './RequestStatusIndicator';
import { countUnresolvedRequests, getUnresolvedRequestsForSession } from '../lib/attention';
import { AgentAvatar, PrecisionCorners } from './ui/IndustrialPrimitives';

type OrgTab = 'overview' | 'people' | 'agents';

interface SecondaryViewsProps {
  mode: 'communication' | 'organization';
  sessions: AgentSession[];
  attentionRequests: AttentionRequest[];
  onJumpToSession: (roomId: RoomId, sessionId: string) => void;
  onSelectAttentionRequest: (req: AttentionRequest) => void;
  activeOrgTab?: OrgTab;
  onChangeOrgTab?: (tab: OrgTab) => void;
}

export function SecondaryViews({
  mode,
  sessions,
  attentionRequests,
  onJumpToSession,
  onSelectAttentionRequest,
  activeOrgTab,
  onChangeOrgTab,
}: SecondaryViewsProps) {
  const [internalOrgTab, setInternalOrgTab] = useState<OrgTab>('overview');
  const orgTab = activeOrgTab ?? internalOrgTab;
  const setOrgTab = (next: OrgTab) => {
    setInternalOrgTab(next);
    onChangeOrgTab?.(next);
  };
  const [selectedSessionId, setSelectedSessionId] = useState<string>(sessions[0]?.id ?? '');

  if (mode === 'communication') {
    return (
      <div className="rounded-xl hq-surface-panel border border-hq-gunmetal/70 p-5 space-y-4">
        <div className="flex items-center justify-between">
          <div>
            <h3 className="font-display text-[15px] font-semibold text-hq-platinum">
              Attention & Inter-Agent Communication Feed
            </h3>
            <p className="text-[12px] text-hq-muted mt-0.5">
              All unresolved and historical requests synchronized with the Attention Center.
            </p>
          </div>
          <span className="text-[11px] font-mono text-hq-gold-primary">
            {countUnresolvedRequests(attentionRequests)} pending
          </span>
        </div>

        <div className="space-y-2.5">
          {attentionRequests.map((req) => {
            const typeMeta = getRequestTypeMeta(req.type);
            return (
              <div
                key={req.id}
                className="p-3.5 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/60 flex items-center justify-between gap-4"
              >
                <div className="space-y-1 min-w-0">
                  <div className="flex items-center gap-2 text-[12px] font-medium text-hq-gold-primary">
                    {typeMeta.icon}
                    <span>{req.agentLabel}</span>
                    <ArrowRight className="w-3 h-3 text-hq-muted" />
                    <span className="text-hq-platinum">{typeMeta.label}</span>
                    <span className="font-mono text-[11px] text-hq-muted">{req.timestamp}</span>
                  </div>
                  <p className="text-[13px] text-hq-platinum/90">{req.description}</p>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <RequestStatusIndicator status={req.status} />
                  <button
                    type="button"
                    onClick={() => onSelectAttentionRequest(req)}
                    className="px-3 py-1.5 rounded-md bg-hq-steel hover:bg-hq-elevated border border-hq-gunmetal/70 text-[12px] font-medium text-hq-platinum cursor-pointer"
                  >
                    Inspect
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      </div>
    );
  }

  const linkedSessions = sessions.filter((s) => Boolean(s.agentId && s.agentName));
  const unlinkedSessions = sessions.filter((s) => !s.agentId || !s.agentName);
  const inspectedSession =
    sessions.find((s) => s.id === selectedSessionId) ?? sessions[0] ?? null;

  const departments = [
    {
      dept: 'Security & Auth',
      lead: 'Claude · agent-hq',
      floor: 'Floor 1 · Waiting Area',
      icon: <Shield className="w-4 h-4 text-hq-gold-primary" />,
      room: 'waiting' as RoomId,
      sessionId: sessions[0]?.id ?? '',
    },
    {
      dept: 'Core Engineering',
      lead: 'MrE · agent-hq 49ab1',
      floor: 'Floor 2 · Development Room',
      icon: <Cpu className="w-4 h-4 text-hq-green" />,
      room: 'development' as RoomId,
      sessionId: sessions[1]?.id ?? sessions[0]?.id ?? '',
    },
    {
      dept: 'Workspace Owner',
      lead: 'risdyanto',
      floor: 'Floor 3 · Command Center',
      icon: <Users className="w-4 h-4 text-hq-cyan" />,
      room: 'command' as RoomId,
      sessionId: sessions[0]?.id ?? '',
    },
  ];

  return (
    <div className="flex-1 min-h-0 overflow-y-auto p-6 bg-hq-deep">
      <div className="max-w-6xl mx-auto space-y-5">
        {/* Header Bar */}
        <div className="relative rounded-xl hq-surface-panel border border-hq-gunmetal/70 p-5 flex flex-wrap items-center justify-between gap-4">
          <PrecisionCorners colorClass="border-hq-gold-warm/75" sizeClass="w-2.5 h-2.5" />
          <div className="flex items-center gap-3.5">
            <div className="w-10 h-10 rounded-lg bg-gradient-to-b from-[#2A2416] to-[#1A160E] border border-hq-gold-warm/75 flex items-center justify-center shrink-0">
              <Building2 className="w-5 h-5 text-hq-gold-primary" />
            </div>
            <div>
              <h2 className="font-display text-lg font-bold tracking-tight text-hq-platinum">
                Agent HQ Organization
              </h2>
              <p className="text-[12.5px] text-hq-muted">
                Department hierarchy, registered AI agent seats, runtime session bindings, and
                reviewer accountability for risdyanto.
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => onJumpToSession('waiting', sessions[0]?.id ?? '')}
            className="px-4 py-2 rounded-lg bg-hq-gold-primary hover:bg-[#FFD466] active:scale-[0.98] text-hq-deep text-[12px] font-display font-bold transition-all cursor-pointer shadow-[0_2px_12px_rgba(255,200,61,0.22)]"
          >
            Return to Command Center
          </button>
        </div>

        {/* Navigation Sub-tabs */}
        <div className="flex items-center justify-between gap-3 flex-wrap">
          <div
            className="flex items-center gap-1 hq-surface-recessed p-1 rounded-lg border border-hq-gunmetal/55"
            role="tablist"
            aria-label="Organization sections"
          >
            {(
              [
                ['overview', 'Overview'],
                ['people', 'People'],
                ['agents', `Agents & Sessions (${sessions.length})`],
              ] as [OrgTab, string][]
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                role="tab"
                aria-selected={orgTab === key}
                onClick={() => setOrgTab(key)}
                className={`px-3.5 py-1.5 rounded-md text-[12px] font-display font-semibold transition-all cursor-pointer border ${
                  orgTab === key
                    ? 'bg-gradient-to-b from-[#2A2416] to-[#1A160E] border-hq-gold-warm/85 text-hq-gold-primary'
                    : 'border-transparent text-hq-muted hover:text-hq-platinum'
                }`}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="text-[11px] font-mono text-hq-muted">
            {linkedSessions.length} registered agent seats · {unlinkedSessions.length} unlinked
            runtime sessions
          </div>
        </div>

        <div className="grid grid-cols-1 lg:grid-cols-[1fr_340px] gap-4 items-start">
          {/* Primary Directory Column */}
          <div className="space-y-4">
            {orgTab === 'overview' && (
              <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
                {departments.map((card) => (
                  <div
                    key={card.dept}
                    className="p-4 rounded-xl bg-hq-canvas border border-hq-gunmetal/65 hover:border-hq-gold-warm/70 transition-colors space-y-3"
                  >
                    <div className="flex items-center gap-2 font-display text-[13px] font-semibold text-hq-platinum">
                      {card.icon}
                      <span>{card.dept}</span>
                    </div>
                    <div>
                      <div className="text-[14px] font-bold text-hq-platinum">{card.lead}</div>
                      <div className="text-[11.5px] font-mono text-hq-muted mt-0.5">
                        {card.floor}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => onJumpToSession(card.room, card.sessionId)}
                      className="text-[12px] font-medium text-hq-gold-primary hover:text-[#FFE394] cursor-pointer"
                    >
                      Focus room →
                    </button>
                  </div>
                ))}
              </div>
            )}

            {orgTab === 'people' && (
              <div className="rounded-xl bg-hq-canvas border border-hq-gunmetal/65 p-4 space-y-3">
                <div className="font-display text-[12px] font-bold uppercase tracking-wider text-hq-muted">
                  Human Operators & Reviewers
                </div>
                <div className="p-3.5 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/60 flex items-center justify-between gap-3">
                  <div className="flex items-center gap-3">
                    <div className="w-9 h-9 rounded-lg bg-gradient-to-b from-[#1E3346] to-[#132230] border border-hq-gold-warm/60 flex items-center justify-center">
                      <Users className="w-4 h-4 text-hq-gold-primary" />
                    </div>
                    <div>
                      <div className="text-[13.5px] font-bold text-hq-platinum">
                        Risdyanto <span className="font-mono text-hq-muted">(@risdyanto)</span>
                      </div>
                      <div className="text-[11.5px] text-hq-muted">
                        Workspace Owner · Primary reviewer for WorkItem approvals
                      </div>
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => onJumpToSession('command', sessions[0]?.id ?? '')}
                    className="px-3 py-1.5 rounded-md bg-hq-steel hover:bg-hq-elevated border border-hq-gunmetal/70 text-[11.5px] font-medium text-hq-gold-primary cursor-pointer"
                  >
                    Command Center →
                  </button>
                </div>
              </div>
            )}

            {/* Registered Agents & Unlinked Runtime Sessions Table/List */}
            <div className="rounded-xl bg-hq-canvas border border-hq-gunmetal/65 overflow-hidden">
              <div className="px-4 py-3 hq-surface-header border-b border-hq-gunmetal/45 flex items-center justify-between">
                <span className="font-display text-[12px] font-bold uppercase tracking-wider text-hq-platinum">
                  {orgTab === 'agents'
                    ? 'Registered Agent Seats & Runtime Sessions'
                    : 'Observed Session Bindings'}
                </span>
                <span className="text-[11px] font-mono text-hq-muted">
                  Agent identity ≠ runtime session
                </span>
              </div>

              <div className="divide-y divide-hq-gunmetal/35">
                {sessions.map((s) => {
                  const isLinked = Boolean(s.agentId && s.agentName);
                  const isSelected = inspectedSession?.id === s.id;
                  const pendingForSession = getUnresolvedRequestsForSession(
                    attentionRequests,
                    s.id
                  ).length;

                  return (
                    <div
                      key={s.id}
                      role="button"
                      tabIndex={0}
                      onClick={() => setSelectedSessionId(s.id)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' || e.key === ' ') {
                          e.preventDefault();
                          setSelectedSessionId(s.id);
                        }
                      }}
                      className={`px-4 py-3 flex flex-wrap items-center justify-between gap-3 cursor-pointer transition-colors ${
                        isSelected
                          ? 'bg-gradient-to-r from-[#2A2213]/60 to-hq-canvas'
                          : 'hover:bg-[#122232]/65'
                      }`}
                    >
                      <div className="flex items-center gap-3 min-w-0">
                        <AgentAvatar
                          agentName={s.agentName}
                          isLinked={isLinked}
                          status={s.status}
                          selected={isSelected}
                        />
                        <div className="min-w-0">
                          <div className="flex items-center gap-2 min-w-0">
                            <span className="text-[13px] font-semibold text-hq-platinum truncate">
                              {isLinked
                                ? `${s.agentName} · ${s.project}`
                                : `Unlinked Session ${s.id.slice(0, 8)}`}
                            </span>
                            {!isLinked && (
                              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-hq-steel border border-hq-gunmetal/65 text-[10px] text-hq-muted">
                                <Link2Off className="w-2.5 h-2.5" />
                                Unlinked
                              </span>
                            )}
                          </div>
                          <div className="text-[11px] font-mono text-hq-muted truncate">
                            {s.id.slice(0, 13)} · {s.runtimeProvider} · {s.roomId}
                          </div>
                        </div>
                      </div>

                      <div className="flex items-center gap-2 shrink-0">
                        {pendingForSession > 0 && (
                          <span className="px-2 py-0.5 rounded-full bg-[#2A2213] border border-hq-gold-warm/75 text-[10.5px] font-mono text-hq-gold-primary">
                            {pendingForSession} pending
                          </span>
                        )}
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            onJumpToSession(s.roomId, s.id);
                          }}
                          className="px-2.5 py-1 rounded-md bg-hq-steel hover:bg-hq-elevated border border-hq-gunmetal/70 text-[11.5px] font-medium text-hq-gold-primary cursor-pointer"
                        >
                          Focus room →
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          </div>

          {/* Right Contextual Profile / Binding Inspector */}
          {inspectedSession && (
            <aside className="relative rounded-xl hq-surface-panel border border-hq-gunmetal/70 p-4 space-y-3.5">
              <PrecisionCorners colorClass="border-hq-gold-warm/60" sizeClass="w-2 h-2" />
              <div className="flex items-center gap-2.5">
                <AgentAvatar
                  agentName={inspectedSession.agentName}
                  isLinked={Boolean(inspectedSession.agentId && inspectedSession.agentName)}
                  status={inspectedSession.status}
                  selected
                  size="lg"
                />
                <div className="min-w-0">
                  <div className="font-display text-[14px] font-bold text-hq-platinum truncate">
                    {inspectedSession.agentName ?? `Session ${inspectedSession.id.slice(0, 8)}`}
                  </div>
                  <div className="text-[11px] font-mono text-hq-muted truncate">
                    {inspectedSession.agentId ?? 'Unlinked runtime process'}
                  </div>
                </div>
              </div>

              <div className="rounded-lg hq-surface-recessed border border-hq-gunmetal/55 divide-y divide-hq-gunmetal/35 text-[11.5px]">
                {[
                  ['Workspace', inspectedSession.project],
                  ['Assigned Room', inspectedSession.roomId],
                  ['Observed Status', inspectedSession.status],
                  ['Runtime', inspectedSession.runtimeProvider],
                  ['Branch', inspectedSession.sessionMeta.branch],
                  ['Last Activity', inspectedSession.lastActivityAt],
                ].map(([label, val]) => (
                  <div key={label} className="px-3 py-2 flex items-center justify-between gap-2">
                    <span className="text-hq-muted">{label}</span>
                    <span className="font-mono text-hq-platinum truncate">{val}</span>
                  </div>
                ))}
              </div>

              <div className="flex items-start gap-2 text-[11.5px] text-hq-muted">
                <Terminal className="w-3.5 h-3.5 text-hq-gold-warm shrink-0 mt-0.5" />
                <span>
                  {inspectedSession.lastActivitySummary ?? 'Observed runtime session'}
                </span>
              </div>

              <button
                type="button"
                onClick={() => onJumpToSession(inspectedSession.roomId, inspectedSession.id)}
                className="w-full py-2 px-3 rounded-lg bg-gradient-to-b from-[#2A2416] to-[#1A160E] hover:border-hq-gold-primary border border-hq-gold-warm/80 text-hq-gold-primary text-[12px] font-display font-semibold cursor-pointer transition-colors"
              >
                Open Session in Virtual Office →
              </button>
            </aside>
          )}
        </div>
      </div>
    </div>
  );
}
