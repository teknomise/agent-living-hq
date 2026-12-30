import type {
  AccountIdentity,
  AgentSession,
  BlockedResolutionAction,
  MultiAgentLayout,
  PermissionDecisionKind,
  WorkItem,
  WorkItemReviewDecision,
  WorkspaceDataset,
  WorkspacePanelSlot,
} from '../types/agentHq';
import { hasUnresolvedRequestForSession, isUnresolvedRequest } from './attention';

/* ---------- Session timeline construction ---------- */

function sessionActivityUpdate(
  session: AgentSession,
  eventMs: number,
  lastActivitySummary: string
): Partial<Pick<AgentSession, 'lastActivityAt' | 'lastActivitySummary' | 'lastActivityEventMs'>> {
  if (eventMs < (session.lastActivityEventMs ?? Number.NEGATIVE_INFINITY)) return {};
  return {
    lastActivityAt: 'Just now',
    lastActivitySummary,
    lastActivityEventMs: eventMs,
  };
}

function sessionAuthorName(session: AgentSession): string {
  return session.agentName ?? `Session ${session.id.slice(0, 8)}`;
}

function appendToSession(
  sessions: AgentSession[],
  sessionId: string,
  update: (session: AgentSession) => AgentSession
): AgentSession[] {
  return sessions.map((s) => (s.id === sessionId ? update(s) : s));
}

/* ---------- Cloning / workspace layout ---------- */

export function cloneDataset(seed: WorkspaceDataset): WorkspaceDataset {
  return JSON.parse(JSON.stringify(seed)) as WorkspaceDataset;
}

/**
 * AHQ-E02.1-R1: identity shown in the UI comes only from the authenticated
 * principal returned by the Control Plane. No person name, role or username
 * is ever invented or taken from seed data.
 */
export function accountFromPrincipal(principal: string): AccountIdentity {
  return {
    accountId: principal,
    username: principal,
    personName: principal,
    role: 'Authenticated user',
  };
}

/**
 * Normal-operation dataset: no sessions, requests, work items, evidence or
 * tasks exist until real native runtime state is connected (E03). The seeded
 * demo dataset stays available to automated tests only.
 */
export function createEmptyDataset(account: AccountIdentity): WorkspaceDataset {
  return {
    account,
    sessions: [],
    attentionRequests: [],
    workItems: [],
    evidenceRecords: [],
    tasks: [],
  };
}

/** Sessions that are actually connected to a runtime (not historical/disconnected). */
export function countConnectedSessions(sessions: readonly AgentSession[]): number {
  return sessions.filter((s) => s.status !== 'historical' && s.status !== 'disconnected').length;
}

export function buildInitialPanels(seed: WorkspaceDataset, maxCount: number): WorkspacePanelSlot[] {
  const active = seed.sessions.filter(
    (s) => s.status !== 'historical' && s.status !== 'disconnected'
  );
  const initialList = active.length > 0 ? active.slice(0, maxCount) : seed.sessions.slice(0, maxCount);
  return initialList.map((s, index) => ({
    panelId: `panel-${index + 1}-${s.id.slice(0, 8)}`,
    sessionId: s.id,
  }));
}

export function getVisiblePanelLimit(layout: MultiAgentLayout): number {
  return layout === 'focus' ? 1 : layout === 'dual' ? 2 : layout === 'quad' ? 4 : 6;
}

/* ---------- Request / review transformations ---------- */

export interface DatasetMutationContext {
  username: string;
  nowTime: string;
  nowMs: number;
}

export function markRequestProcessing(
  prev: WorkspaceDataset,
  requestId: string
): WorkspaceDataset {
  const request = prev.attentionRequests.find((r) => r.id === requestId);
  if (!request || request.type !== 'permission_required') return prev;
  if (request.status !== 'pending' && request.status !== 'failed') return prev;
  return {
    ...prev,
    attentionRequests: prev.attentionRequests.map((r) =>
      r.id === requestId ? { ...r, status: 'processing', errorMessage: undefined } : r
    ),
  };
}

export function applyPermissionDecision(
  prev: WorkspaceDataset,
  requestId: string,
  decision: PermissionDecisionKind,
  ctx: DatasetMutationContext
): WorkspaceDataset {
  const req = prev.attentionRequests.find((r) => r.id === requestId);
  if (!req || req.type !== 'permission_required') return prev;
  if (
    req.status !== 'pending' &&
    req.status !== 'failed' &&
    req.status !== 'processing'
  ) {
    return prev;
  }

  const nextRequests = prev.attentionRequests.map((r) =>
    r.id === requestId
      ? {
          ...r,
          status: decision,
          resolvedBy: ctx.username,
          resolvedAt: ctx.nowTime,
        }
      : r
  );

  const nextSessions = appendToSession(prev.sessions, req.sessionId, (s) => {
    const stillHasUnresolved = hasUnresolvedRequestForSession(nextRequests, s.id);
    const requestTitle = req.actionLabel ?? req.title;

    return {
      ...s,
      status: stillHasUnresolved ? ('needs-you' as const) : ('live' as const),
      ...sessionActivityUpdate(
        s,
        ctx.nowMs,
        `${requestTitle} ${decision === 'approved' ? 'approved' : 'rejected'}`
      ),
      workingLabel: stillHasUnresolved ? s.workingLabel : undefined,
      timeline: [
        ...s.timeline,
        {
          id: `res-${requestId}-${ctx.nowMs}`,
          kind: 'resolution_record' as const,
          requestId,
          requestTitle,
          decision,
          actor: ctx.username,
          timestamp: ctx.nowTime,
        },
        {
          id: `agent-after-${requestId}-${ctx.nowMs}`,
          kind: 'agent_message' as const,
          authorName: sessionAuthorName(s),
          text:
            decision === 'approved'
              ? `Izin "${requestTitle}" disetujui oleh ${ctx.username}. Melanjutkan verifikasi terhadap environment target.`
              : `Izin "${requestTitle}" ditolak oleh ${ctx.username}. Eksekusi pada environment target dibatalkan dengan aman.`,
        },
      ],
    };
  });

  return {
    ...prev,
    attentionRequests: nextRequests,
    sessions: nextSessions,
  };
}

export function applyUserInputReply(
  prev: WorkspaceDataset,
  requestId: string,
  replyText: string,
  ctx: DatasetMutationContext
): WorkspaceDataset {
  const req = prev.attentionRequests.find((r) => r.id === requestId);
  if (!req || req.type !== 'user_input_required' || !isUnresolvedRequest(req)) return prev;

  const nextRequests = prev.attentionRequests.map((r) =>
    r.id === requestId
      ? {
          ...r,
          status: 'resolved' as const,
          userReply: replyText,
          resolvedBy: ctx.username,
          resolvedAt: ctx.nowTime,
        }
      : r
  );

  const nextSessions = appendToSession(prev.sessions, req.sessionId, (s) => {
    const stillHasUnresolved = hasUnresolvedRequestForSession(nextRequests, s.id);
    return {
      ...s,
      status: stillHasUnresolved ? ('needs-you' as const) : ('live' as const),
      ...sessionActivityUpdate(s, ctx.nowMs, `Replied: "${replyText}"`),
      workingLabel: stillHasUnresolved ? s.workingLabel : undefined,
      timeline: [
        ...s.timeline,
        {
          id: `res-input-${requestId}-${ctx.nowMs}`,
          kind: 'resolution_record' as const,
          requestId,
          requestTitle: req.question ?? req.title,
          decision: 'resolved' as const,
          actor: ctx.username,
          timestamp: ctx.nowTime,
          note: replyText,
        },
        {
          id: `agent-input-ack-${requestId}-${ctx.nowMs}`,
          kind: 'agent_message' as const,
          authorName: sessionAuthorName(s),
          text: `Dicatat: "${replyText}". Konfigurasi akan mengikuti pilihan tersebut tanpa mengubah status permission runtime.`,
        },
      ],
    };
  });

  return {
    ...prev,
    attentionRequests: nextRequests,
    sessions: nextSessions,
  };
}

export function applyResolveBlockedRequest(
  prev: WorkspaceDataset,
  requestId: string,
  action: BlockedResolutionAction,
  ctx: DatasetMutationContext
): WorkspaceDataset {
  const req = prev.attentionRequests.find((r) => r.id === requestId);
  if (!req || req.type !== 'execution_blocked' || action === 'acknowledge') return prev;
  if (req.status !== 'pending' && req.status !== 'failed') return prev;

  const resolutionNote =
    action === 'retry' ? 'Retry requested' : 'Blocked state dismissed by operator';

  const nextRequests = prev.attentionRequests.map((r) =>
    r.id === requestId
      ? {
          ...r,
          status: 'resolved' as const,
          resolvedBy: ctx.username,
          resolvedAt: ctx.nowTime,
          resolutionNote,
        }
      : r
  );

  const nextSessions = appendToSession(prev.sessions, req.sessionId, (s) => {
    const stillHasUnresolved = hasUnresolvedRequestForSession(nextRequests, s.id);
    return {
      ...s,
      status: stillHasUnresolved ? ('needs-you' as const) : ('live' as const),
      ...sessionActivityUpdate(
        s,
        ctx.nowMs,
        action === 'retry' ? 'Retry requested' : 'Blocked state dismissed'
      ),
      workingLabel: stillHasUnresolved ? s.workingLabel : undefined,
      timeline: [
        ...s.timeline,
        {
          id: `res-blocked-${requestId}-${ctx.nowMs}`,
          kind: 'resolution_record' as const,
          requestId,
          requestTitle: req.description,
          decision: 'resolved' as const,
          actor: ctx.username,
          timestamp: ctx.nowTime,
          note: resolutionNote,
        },
        {
          id: `agent-unblock-${requestId}-${ctx.nowMs}`,
          kind: 'agent_message' as const,
          authorName: sessionAuthorName(s),
          text:
            action === 'retry'
              ? `Retry requested by ${ctx.username}. Execution can continue if the blocking condition was cleared.`
              : `Blocked state dismissed by ${ctx.username}. Execution remains paused until a later retry.`,
        },
      ],
    };
  });

  return {
    ...prev,
    attentionRequests: nextRequests,
    sessions: nextSessions,
  };
}

export function getWorkReviewBlockReason(
  workItem: WorkItem,
  username: string
): string | null {
  const unverifiedCount = workItem.acceptanceCriteria.filter((c) => !c.verified).length;
  if (unverifiedCount > 0) return `${unverifiedCount} acceptance criterion unverified`;
  if (workItem.hasFailedTests) return 'Test suite has failing assertions';
  if (workItem.evidenceIds.length === 0) return 'Evidence record missing';
  if (workItem.assignedReviewer !== username) return `Assigned to ${workItem.assignedReviewer}`;
  return null;
}

export function canApproveWorkItem(
  workItem: WorkItem,
  username: string
): boolean {
  return getWorkReviewBlockReason(workItem, username) === null;
}

export function applyWorkReviewDecision(
  prev: WorkspaceDataset,
  workItemId: string,
  decision: WorkItemReviewDecision,
  note: string | undefined,
  ctx: DatasetMutationContext
): WorkspaceDataset {
  const wi = prev.workItems.find((w) => w.id === workItemId);
  if (!wi || wi.reviewStatus !== 'pending') return prev;

  // Enforce review safeguards before approving
  if (decision === 'approved' && !canApproveWorkItem(wi, ctx.username)) {
    return prev;
  }

  const nextWorkItems = prev.workItems.map((w) =>
    w.id === workItemId
      ? {
          ...w,
          reviewStatus: decision,
          reviewNote: note,
          reviewedBy: ctx.username,
          reviewedAt: ctx.nowTime,
        }
      : w
  );

  const linkedReq = prev.attentionRequests.find(
    (r) =>
      r.workItemId === workItemId &&
      r.type === 'work_ready_for_review' &&
      r.status === 'pending'
  );
  const nextRequests = prev.attentionRequests.map((r) =>
    r.workItemId === workItemId &&
    r.type === 'work_ready_for_review' &&
    r.status === 'pending'
      ? {
          ...r,
          status: decision,
          resolvedBy: ctx.username,
          resolvedAt: ctx.nowTime,
          resolutionNote: note,
        }
      : r
  );

  const nextSessions = appendToSession(prev.sessions, wi.sessionId, (s) => {
    const stillNeedsYou = hasUnresolvedRequestForSession(nextRequests, s.id);
    return {
      ...s,
      status: stillNeedsYou ? ('needs-you' as const) : ('live' as const),
      ...sessionActivityUpdate(
        s,
        ctx.nowMs,
        `${wi.id} ${decision === 'approved' ? 'approved' : decision === 'rejected' ? 'rejected' : 'changes requested'}`
      ),
      workingLabel: hasUnresolvedRequestForSession(nextRequests, s.id) ? s.workingLabel : undefined,
      timeline: [
        ...s.timeline,
        {
          id: `res-work-${workItemId}-${ctx.nowMs}`,
          kind: 'resolution_record' as const,
          requestId: linkedReq?.id ?? wi.id,
          requestTitle: `${wi.id} (${wi.revision})`,
          decision,
          actor: ctx.username,
          timestamp: ctx.nowTime,
          note,
        },
      ],
    };
  });

  return {
    ...prev,
    workItems: nextWorkItems,
    attentionRequests: nextRequests,
    sessions: nextSessions,
  };
}

/* ---------- Messaging ---------- */

export function addUserMessage(
  prev: WorkspaceDataset,
  sessionId: string,
  text: string,
  msgId: string,
  timestamp: string,
  eventMs: number = Date.now()
): WorkspaceDataset {
  // Chat messages NEVER automatically approve any runtime permission request
  const session = prev.sessions.find((s) => s.id === sessionId);
  if (!session || session.timeline.some((item) => item.id === msgId)) return prev;

  return {
    ...prev,
    sessions: appendToSession(prev.sessions, sessionId, (s) => ({
      ...s,
      ...sessionActivityUpdate(s, eventMs, text),
      timeline: [
        ...s.timeline,
        {
          id: msgId,
          kind: 'user_message' as const,
          authorName: 'You',
          text,
          timestamp,
          deliveryStatus: 'sending' as const,
        },
      ],
    })),
  };
}

export function markMessageDelivered(
  prev: WorkspaceDataset,
  sessionId: string,
  msgId: string
): WorkspaceDataset {
  const session = prev.sessions.find((s) => s.id === sessionId);
  if (!session) return prev;
  const matching = session.timeline.some(
    (item) =>
      item.kind === 'user_message' &&
      item.id === msgId &&
      item.deliveryStatus === 'sending'
  );
  if (!matching) return prev;

  return {
    ...prev,
    sessions: appendToSession(prev.sessions, sessionId, (s) => ({
      ...s,
      timeline: s.timeline.map((item) =>
        item.kind === 'user_message' &&
        item.id === msgId &&
        item.deliveryStatus === 'sending'
          ? { ...item, deliveryStatus: 'delivered' as const }
          : item
      ),
    })),
  };
}

export function addAgentReply(
  prev: WorkspaceDataset,
  sessionId: string,
  text: string,
  msgId: string,
  eventMs: number = Date.now(),
  timestamp?: string
): WorkspaceDataset {
  const session = prev.sessions.find((s) => s.id === sessionId);
  if (!session || session.timeline.some((item) => item.id === msgId)) return prev;

  const agentText = `Pesan diterima: "${text}". Catatan percakapan diperbarui (tindakan izin tetap memerlukan keputusan eksplisit pada kartu terkait).`;
  const agentTimestamp =
    timestamp ??
    `Today, ${new Date(eventMs).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;

  return {
    ...prev,
    sessions: appendToSession(prev.sessions, sessionId, (s) => ({
      ...s,
      ...sessionActivityUpdate(s, eventMs, agentText),
      timeline: [
        ...s.timeline,
        {
          id: msgId,
          kind: 'agent_message' as const,
          authorName: sessionAuthorName(s),
          text: agentText,
          timestamp: agentTimestamp,
        },
      ],
    })),
  };
}
