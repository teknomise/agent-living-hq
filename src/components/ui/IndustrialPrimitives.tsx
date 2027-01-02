import { Bot, Link2Off, SquareTerminal, Terminal, Unplug, Building2, MessageSquare, Blocks } from 'lucide-react';
import { AgentSession, WorkspaceTab } from '../../types/agentHq';

export function PrecisionCorners({
  colorClass = 'border-hq-gold-warm/85',
  sizeClass = 'w-2.5 h-2.5',
}: {
  colorClass?: string;
  sizeClass?: string;
}) {
  return (
    <>
      <span
        aria-hidden="true"
        className={`pointer-events-none absolute top-0 left-0 ${sizeClass} border-t-2 border-l-2 ${colorClass} rounded-tl-[10px]`}
      />
      <span
        aria-hidden="true"
        className={`pointer-events-none absolute top-0 right-0 ${sizeClass} border-t-2 border-r-2 ${colorClass} rounded-tr-[10px]`}
      />
      <span
        aria-hidden="true"
        className={`pointer-events-none absolute bottom-0 left-0 ${sizeClass} border-b-2 border-l-2 ${colorClass} rounded-bl-[10px]`}
      />
      <span
        aria-hidden="true"
        className={`pointer-events-none absolute bottom-0 right-0 ${sizeClass} border-b-2 border-r-2 ${colorClass} rounded-br-[10px]`}
      />
    </>
  );
}

interface AgentAvatarProps {
  agentName?: string;
  isLinked: boolean;
  status?: AgentSession['status'];
  selected?: boolean;
  size?: 'sm' | 'md' | 'lg';
}

export function AgentAvatar({
  agentName,
  isLinked,
  status,
  selected = false,
  size = 'md',
}: AgentAvatarProps) {
  const isOffline = status === 'historical' || status === 'disconnected';
  const sizeBox =
    size === 'sm' ? 'w-7 h-7 rounded-md' : size === 'lg' ? 'w-10 h-10 rounded-lg' : 'w-8 h-8 rounded-lg';

  const frameClass = selected
    ? 'bg-gradient-to-b from-[#2E2614] to-[#1A150B] border-hq-gold-warm shadow-[inset_0_1px_0_rgba(255,200,61,0.18)]'
    : isOffline
    ? 'bg-hq-canvas border-[#263847]'
    : 'bg-gradient-to-b from-[#1F3446] to-[#132230] border-hq-gunmetal/80';

  if (agentName === 'Claude') {
    return (
      <div className={`${sizeBox} border flex items-center justify-center shrink-0 ${frameClass}`}>
        <img
          src="/assets/claude-waiting.png"
          alt="Claude"
          className={size === 'lg' ? 'w-6 h-7 object-contain' : 'w-5 h-6 object-contain'}
        />
      </div>
    );
  }

  return (
    <div className={`${sizeBox} border flex items-center justify-center shrink-0 ${frameClass}`}>
      {isLinked ? (
        <Bot className={size === 'lg' ? 'w-5 h-5 text-hq-cyan' : 'w-4 h-4 text-hq-cyan'} />
      ) : status === 'disconnected' ? (
        <Unplug className="w-4 h-4 text-hq-red/85" />
      ) : status === 'historical' ? (
        <Terminal className="w-4 h-4 text-hq-muted" />
      ) : (
        <Link2Off className="w-4 h-4 text-hq-muted" />
      )}
    </div>
  );
}

export function WorkspaceModeSwitcher({
  workspaceTab,
  isInCommandCenter = true,
  onChangeWorkspaceTab,
  compact = false,
}: {
  workspaceTab: WorkspaceTab;
  isInCommandCenter?: boolean;
  onChangeWorkspaceTab: (tab: WorkspaceTab) => void;
  compact?: boolean;
}) {
  const tabs: { id: WorkspaceTab; label: string; shortLabel: string; icon: React.ReactNode }[] = [
    { id: 'office', label: 'Office', shortLabel: 'Office', icon: <Building2 className="w-4 h-4 shrink-0" /> },
    { id: 'communication', label: 'Communication', shortLabel: 'Comms', icon: <MessageSquare className="w-4 h-4 shrink-0" /> },
    { id: 'multi-agent', label: 'Multi-Agent', shortLabel: 'Multi', icon: <Blocks className="w-4 h-4 shrink-0" /> },
    { id: 'terminal', label: 'Terminal', shortLabel: 'Terminal', icon: <SquareTerminal className="w-4 h-4 shrink-0" /> },
  ];

  return (
    <div
      className="flex items-center gap-0.5 bg-hq-deep/90 p-0.5 rounded-lg border border-hq-gunmetal/70 shadow-[inset_0_1px_2px_rgba(0,0,0,0.55)] shrink-0"
      role="tablist"
      aria-label="Primary workspace modes"
    >
      {tabs.map((tab) => {
        const active = isInCommandCenter && workspaceTab === tab.id;
        return (
          <button
            key={tab.id}
            type="button"
            role="tab"
            aria-selected={active}
            aria-label={tab.shortLabel === tab.label ? tab.label : `${tab.label}, ${tab.shortLabel}`}
            title={tab.label}
            onClick={() => onChangeWorkspaceTab(tab.id)}
            className={`relative flex items-center gap-1 min-[1800px]:gap-1.5 ${
              compact ? 'px-2 py-1.5' : 'px-1 min-[440px]:px-1.5 min-[1800px]:px-3 py-1.5'
            } rounded-md text-[12.5px] font-medium transition-all duration-150 whitespace-nowrap shrink-0 cursor-pointer border active:scale-[0.98] ${
              active
                ? 'bg-hq-elevated text-hq-platinum border-hq-muted/75 shadow-[inset_0_1px_0_rgba(213,223,229,0.14)]'
                : 'text-hq-muted hover:text-hq-platinum hover:bg-hq-steel/65 border-transparent'
            }`}
          >
            <span className={active ? 'text-hq-gold-warm' : 'text-current'}>{tab.icon}</span>
            {!compact && (
              <>
                <span className="font-display hud-label-short">{tab.shortLabel}</span>
              </>
            )}
            {active && (
              <span
                aria-hidden="true"
                className="pointer-events-none absolute inset-x-2 -bottom-[1px] h-[2px] rounded-full bg-hq-gold-warm"
              />
            )}
          </button>
        );
      })}
    </div>
  );
}
