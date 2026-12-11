import type { MultiAgentLayout, TopSection, WorkspaceTab } from '../types/agentHq';

export type OrgSubTab = 'overview' | 'people' | 'agents';

export interface ViewSummaryContext {
  topSection: TopSection;
  orgTab: OrgSubTab;
  workspaceTab: WorkspaceTab;
  splitView: boolean;
  inspectorOpen: boolean;
  commNavigatorOpen: boolean;
  multiAgentLayout: MultiAgentLayout;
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
  return ctx.multiAgentLayout === 'dual'
    ? 'Dual'
    : ctx.multiAgentLayout === 'quad'
    ? 'Quad'
    : ctx.multiAgentLayout === 'six'
    ? 'Six'
    : 'Focus';
}
