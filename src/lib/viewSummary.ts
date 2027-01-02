import type { TopSection, WorkspaceTab } from '../types/agentHq';
import type { Mode } from './multiLayout';

export type OrgSubTab = 'overview' | 'people' | 'agents';

export interface ViewSummaryContext {
  topSection: TopSection;
  orgTab: OrgSubTab;
  workspaceTab: WorkspaceTab;
  splitView: boolean;
  inspectorOpen: boolean;
  commNavigatorOpen: boolean;
  multiAgentMode: Mode;
  /** E05 batch 5.3: the list of sessions of the Terminal view. */
  terminalSidebar?: boolean;
}

export function getCurrentViewSummary(ctx: ViewSummaryContext): string {
  if (ctx.topSection === 'organization') {
    return ctx.orgTab === 'agents' ? 'Agents' : ctx.orgTab === 'people' ? 'People' : 'Overview';
  }
  if (ctx.workspaceTab === 'office') {
    return ctx.splitView && ctx.inspectorOpen ? 'Split' : 'Full';
  }
  if (ctx.workspaceTab === 'communication') {
    if (!ctx.commNavigatorOpen && !ctx.inspectorOpen) return 'Focus';
    return ctx.inspectorOpen && ctx.commNavigatorOpen ? '3-Col' : 'Split';
  }
  if (ctx.workspaceTab === 'terminal') return ctx.terminalSidebar === false ? 'Full' : 'Split';
  return ctx.multiAgentMode === 'grid' ? 'Grid' : ctx.multiAgentMode === 'focus' ? 'Focus' : 'Split';
}
