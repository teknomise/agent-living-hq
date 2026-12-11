import { RefObject, KeyboardEvent } from 'react';
import {
  LayoutGrid,
  Building2,
  Bot,
  Users,
  Check,
  CheckSquare,
  ListTodo,
  RotateCcw,
  Download,
  Keyboard,
} from 'lucide-react';
import type { TaskItem, TopSection } from '../types/agentHq';
import type { OrgSubTab } from '../lib/viewSummary';
import { PrecisionCorners } from './ui/IndustrialPrimitives';

export interface ManagementMenuProps {
  panelRef: RefObject<HTMLDivElement | null>;
  topSection: TopSection;
  orgTab: OrgSubTab;
  sessionsCount: number;
  pendingApprovalsCount: number;
  tasks: TaskItem[];
  onClose: () => void;
  onChangeTopSection: (section: TopSection) => void;
  onChangeOrgTab: (tab: OrgSubTab) => void;
  onResetLayout: () => void;
  onExportTranscript: () => void;
  onShowApprovals: () => void;
  onShowTasks: () => void;
  onKeyDown: (e: KeyboardEvent<HTMLDivElement>) => void;
}

export function ManagementMenu({
  panelRef,
  topSection,
  orgTab,
  sessionsCount,
  pendingApprovalsCount,
  tasks,
  onClose,
  onChangeTopSection,
  onChangeOrgTab,
  onResetLayout,
  onExportTranscript,
  onShowApprovals,
  onShowTasks,
  onKeyDown,
}: ManagementMenuProps) {
  return (
            <div
              ref={panelRef}
              role="menu"
              aria-label="Management navigation"
              onKeyDown={onKeyDown}
              className="hq-popover-enter absolute left-0 mt-2.5 w-72 rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_24px_56px_rgba(0,0,0,0.84)] py-2 z-50 overflow-hidden"
            >
              <PrecisionCorners colorClass="border-hq-gold-warm/70" sizeClass="w-2.5 h-2.5" />

              <div className="px-3.5 pt-1 pb-1.5 text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                Management
              </div>

              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  onChangeTopSection('command-center');
                  onClose();
                }}
                className={`w-full px-3.5 py-2 text-left text-[12.5px] flex items-center justify-between gap-2.5 cursor-pointer transition-colors ${
                  topSection === 'command-center'
                    ? 'bg-hq-elevated/90 text-hq-platinum'
                    : 'text-hq-platinum hover:bg-hq-steel'
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <LayoutGrid
                    className={`w-4 h-4 ${
                      topSection === 'command-center' ? 'text-hq-gold-warm' : 'text-hq-muted'
                    }`}
                  />
                  <span className="font-medium">Command Center</span>
                </span>
                {topSection === 'command-center' && <Check className="w-3.5 h-3.5 text-hq-gold-warm" />}
              </button>

              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  onChangeOrgTab('overview');
                  onChangeTopSection('organization');
                  onClose();
                }}
                className={`w-full px-3.5 py-2 text-left text-[12.5px] flex items-center justify-between gap-2.5 cursor-pointer transition-colors ${
                  topSection === 'organization' && orgTab === 'overview'
                    ? 'bg-hq-elevated/90 text-hq-platinum'
                    : 'text-hq-platinum hover:bg-hq-steel'
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Building2
                    className={`w-4 h-4 ${
                      topSection === 'organization' ? 'text-hq-green' : 'text-hq-muted'
                    }`}
                  />
                  <span className="font-medium">Organization</span>
                </span>
                {topSection === 'organization' && orgTab === 'overview' && (
                  <Check className="w-3.5 h-3.5 text-hq-gold-warm" />
                )}
              </button>

              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  onChangeOrgTab('agents');
                  onChangeTopSection('organization');
                  onClose();
                }}
                className={`w-full px-3.5 py-2 text-left text-[12.5px] flex items-center justify-between gap-2.5 cursor-pointer transition-colors ${
                  topSection === 'organization' && orgTab === 'agents'
                    ? 'bg-hq-elevated/90 text-hq-platinum'
                    : 'text-hq-platinum hover:bg-hq-steel'
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Bot className="w-4 h-4 text-hq-muted" />
                  <span>Agents & Sessions</span>
                </span>
                <span className="font-mono text-[11px] text-hq-muted tabular-nums">
                  {sessionsCount}
                </span>
              </button>

              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  onChangeOrgTab('people');
                  onChangeTopSection('organization');
                  onClose();
                }}
                className={`w-full px-3.5 py-2 text-left text-[12.5px] flex items-center justify-between gap-2.5 cursor-pointer transition-colors ${
                  topSection === 'organization' && orgTab === 'people'
                    ? 'bg-hq-elevated/90 text-hq-platinum'
                    : 'text-hq-platinum hover:bg-hq-steel'
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Users className="w-4 h-4 text-hq-muted" />
                  <span>People & Reviewers</span>
                </span>
                {topSection === 'organization' && orgTab === 'people' && (
                  <Check className="w-3.5 h-3.5 text-hq-gold-warm" />
                )}
              </button>

              <div className="my-1.5 border-t border-hq-gunmetal/45" />
              <div className="px-3.5 pt-0.5 pb-1.5 text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                Operations
              </div>

              <button
                type="button"
                role="menuitem"
                onClick={() => onShowApprovals()}
                className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between gap-2.5 cursor-pointer transition-colors"
              >
                <span className="flex items-center gap-2.5">
                  <CheckSquare className="w-4 h-4 text-hq-gold-warm" />
                  <span>Approvals (WorkItems)</span>
                </span>
                <span className="font-mono text-[11px] text-hq-gold-warm tabular-nums">
                  {pendingApprovalsCount}
                </span>
              </button>

              <button
                type="button"
                role="menuitem"
                onClick={() => onShowTasks()}
                className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between gap-2.5 cursor-pointer transition-colors"
              >
                <span className="flex items-center gap-2.5">
                  <ListTodo className="w-4 h-4 text-hq-cyan" />
                  <span>Tasks</span>
                </span>
                <span className="font-mono text-[11px] text-hq-cyan tabular-nums">
                  {tasks.length}
                </span>
              </button>

              <div className="my-1.5 border-t border-hq-gunmetal/45" />

              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  onResetLayout();
                  onClose();
                }}
                className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center gap-2.5 cursor-pointer transition-colors"
              >
                <RotateCcw className="w-4 h-4 text-hq-muted" />
                <span>Reset floorplan view</span>
              </button>

              <button
                type="button"
                role="menuitem"
                onClick={onExportTranscript}
                className="w-full px-3.5 py-2 text-left text-[12.5px] text-hq-platinum hover:bg-hq-steel flex items-center gap-2.5 cursor-pointer transition-colors"
              >
                <Download className="w-4 h-4 text-hq-muted" />
                <span>Export transcript JSON</span>
              </button>

              <div className="px-3.5 py-1.5 text-[11px] text-hq-muted flex items-center justify-between">
                <span className="flex items-center gap-2">
                  <Keyboard className="w-3.5 h-3.5" /> Zoom Shortcuts
                </span>
                <span className="font-mono text-hq-muted">+ / -</span>
              </div>
            </div>
  );
}
