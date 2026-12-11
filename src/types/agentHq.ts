export type FloorId = 'all' | 'F3' | 'F2' | 'F1';

export type RoomId =
  | 'planning'
  | 'meeting'
  | 'command'
  | 'focus'
  | 'research'
  | 'print'
  | 'development'
  | 'pantry'
  | 'operations'
  | 'restroom'
  | 'waiting'
  | 'reception';

export type TopSection = 'command-center' | 'organization';
export type WorkspaceTab = 'office' | 'communication' | 'multi-agent';
export type MultiAgentLayout = 'dual' | 'quad' | 'six' | 'focus';
export type InspectorTab = 'conversation' | 'work' | 'files' | 'evidence' | 'session';

export interface WorkspacePanelSlot {
  panelId: string;
  sessionId: string;
}

export interface SessionDraftState {
  text: string;
  attachedFile: string | null;
}

export type AttentionRequestType =
  | 'permission_required'
  | 'user_input_required'
  | 'work_ready_for_review'
  | 'execution_blocked'
  | 'execution_failed'
  | 'delivery_uncertain';

export type RequestLifecycleStatus =
  | 'pending'
  | 'processing'
  | 'approved'
  | 'rejected'
  | 'changes_requested'
  | 'resolved'
  | 'expired'
  | 'failed'
  | 'unknown';

export interface AccountIdentity {
  accountId: string;
  username: string;
  personName: string;
  role: string;
}

export interface ToolActivity {
  id: string;
  title: string;
  status: 'done' | 'running' | 'pending';
  icon: 'doc' | 'search' | 'flask' | 'terminal' | 'shield';
  duration: string;
  detail: string;
}

export interface AcceptanceCriterion {
  id: string;
  label: string;
  verified: boolean;
}

export interface EvidenceRecord {
  id: string;
  workItemId: string;
  label: string;
  suite: string;
  passed: number;
  total: number;
  time: string;
  status: 'passed' | 'failed';
}

export interface WorkItem {
  id: string;
  sessionId: string;
  assignmentId: string;
  title: string;
  revision: string;
  assignedReviewer: string;
  acceptanceCriteria: AcceptanceCriterion[];
  evidenceIds: string[];
  evidenceSummary: string;
  testSummary?: string;
  hasFailedTests?: boolean;
  executionState: 'in_progress' | 'ready_for_review' | 'completed';
  reviewStatus: RequestLifecycleStatus;
  reviewNote?: string;
  reviewedBy?: string;
  reviewedAt?: string;
}

export type WorkItemReviewDecision = 'approved' | 'rejected' | 'changes_requested';
export type PermissionDecisionKind = 'approved' | 'rejected';
export type BlockedResolutionAction = 'retry' | 'dismiss';

/** Shared conversation request-resolution actions injected into conversation surfaces. */
export interface RequestDecisionActions {
  onPermissionDecision: (requestId: string, decision: PermissionDecisionKind) => void;
  onUserInputReply: (requestId: string, replyText: string) => void;
  onResolveBlockedRequest: (requestId: string, action: BlockedResolutionAction) => void;
  onWorkReviewDecision: (
    workItemId: string,
    decision: WorkItemReviewDecision,
    note?: string
  ) => void;
}

export interface AttentionRequest {
  id: string;
  sessionId: string;
  roomId: RoomId;
  agentLabel: string;
  shortTag: string;
  type: AttentionRequestType;
  title: string;
  description: string;
  timestamp: string;
  status: RequestLifecycleStatus;
  impact?: 'Low' | 'Medium' | 'High';
  timelineItemId?: string;
  // Permission metadata
  actionLabel?: string;
  environment?: string;
  reason?: string;
  // User input metadata
  question?: string;
  choices?: string[];
  userReply?: string;
  // Work review linkage
  workItemId?: string;
  // Resolution & error tracking
  resolvedBy?: string;
  resolvedAt?: string;
  resolutionNote?: string;
  errorMessage?: string;
}

export type MessageDeliveryStatus = 'delivered' | 'sending' | 'queued' | 'uncertain' | 'failed';

export type ConversationTimelineItem =
  | {
      id: string;
      kind: 'user_message';
      authorName: string;
      text: string;
      timestamp?: string;
      deliveryStatus?: MessageDeliveryStatus;
    }
  | {
      id: string;
      kind: 'agent_message';
      authorName: string;
      text: string;
      activities?: ToolActivity[];
      followUpText?: string;
      timestamp?: string;
    }
  | {
      id: string;
      kind: 'permission_request';
      requestId: string;
    }
  | {
      id: string;
      kind: 'user_input_request';
      requestId: string;
    }
  | {
      id: string;
      kind: 'work_approval';
      requestId: string;
      workItemId: string;
    }
  | {
      id: string;
      kind: 'blocked_execution';
      requestId: string;
    }
  | {
      id: string;
      kind: 'resolution_record';
      requestId: string;
      requestTitle: string;
      decision: RequestLifecycleStatus;
      actor: string;
      timestamp: string;
      note?: string;
    };

export interface AgentSession {
  id: string;
  agentId?: string;
  agentName?: string;
  project: string;
  shortTag: string;
  roomId: RoomId;
  runtimeProvider: 'claude-code';
  status: 'live' | 'needs-you' | 'idle' | 'historical' | 'disconnected';
  lastActivityAt: string;
  lastActivitySummary?: string;
  /** Monotonic local event time used to prevent stale activity overwrites. */
  lastActivityEventMs?: number;
  workingLabel?: string;
  transcriptUnavailable?: boolean;
  transcriptUnavailableReason?: string;
  timeline: ConversationTimelineItem[];
  filesChanged: { path: string; additions: number; deletions: number; status: 'modified' | 'verified' }[];
  sessionMeta: {
    model: string;
    branch: string;
    uptime: string;
    tokensUsed: string;
    sandbox: string;
  };
}

export interface RoomDefinition {
  id: RoomId;
  label: string;
  shortLabel?: string;
  floor: 'F3' | 'F2' | 'F1';
  col: number;
  row: number;
  countBadge?: number;
  quickJump?: boolean;
}

export interface TaskItem {
  id: string;
  title: string;
  assignee: string;
  room: string;
  priority: 'high' | 'normal';
  status: 'in-progress' | 'needs-review';
}

export interface WorkspaceDataset {
  account: AccountIdentity;
  sessions: AgentSession[];
  attentionRequests: AttentionRequest[];
  workItems: WorkItem[];
  evidenceRecords: EvidenceRecord[];
  tasks: TaskItem[];
}
