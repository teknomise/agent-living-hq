import type {
  AttentionRequest,
  AttentionRequestType,
  RequestLifecycleStatus,
  WorkItem,
} from '../types/agentHq';

/* Shared attention / request status selectors used across HUD, Office, and workspaces. */

export const UNRESOLVED_REQUEST_STATUSES: RequestLifecycleStatus[] = [
  'pending',
  'processing',
  'failed',
  'unknown',
];

export const ATTENTION_TYPE_PRIORITY: AttentionRequestType[] = [
  'permission_required',
  'execution_blocked',
  'user_input_required',
  'work_ready_for_review',
  'execution_failed',
  'delivery_uncertain',
];

export function isUnresolvedStatus(status: RequestLifecycleStatus): boolean {
  return UNRESOLVED_REQUEST_STATUSES.includes(status);
}

export function isUnresolvedRequest(request: AttentionRequest): boolean {
  return isUnresolvedStatus(request.status);
}

export function getUnresolvedRequests(requests: AttentionRequest[]): AttentionRequest[] {
  return requests.filter(isUnresolvedRequest);
}

export function getUnresolvedRequestsForSession(
  requests: AttentionRequest[],
  sessionId: string
): AttentionRequest[] {
  return requests.filter((r) => r.sessionId === sessionId && isUnresolvedStatus(r.status));
}

export function hasUnresolvedRequestForSession(
  requests: AttentionRequest[],
  sessionId: string
): boolean {
  return requests.some((r) => r.sessionId === sessionId && isUnresolvedStatus(r.status));
}

export function countUnresolvedRequests(requests: AttentionRequest[]): number {
  return requests.reduce((count, r) => (isUnresolvedStatus(r.status) ? count + 1 : count), 0);
}

export function countPendingWorkReviews(workItems: WorkItem[]): number {
  return workItems.filter((w) => w.reviewStatus === 'pending').length;
}

export function getPendingWorkReviews(workItems: WorkItem[]): WorkItem[] {
  return workItems.filter((w) => w.reviewStatus === 'pending');
}

export function getReviewedWorkItems(workItems: WorkItem[]): WorkItem[] {
  return workItems.filter((w) => w.reviewStatus !== 'pending');
}

/**
 * Highest-priority unresolved request for a session plus the total unresolved count.
 * `statuses` allows callers to match their historical semantics; `priority` selects ordering.
 */
export function getPrimaryAttention(
  requests: AttentionRequest[],
  sessionId: string,
  statuses: RequestLifecycleStatus[] = UNRESOLVED_REQUEST_STATUSES,
  priority: AttentionRequestType[] = ATTENTION_TYPE_PRIORITY
): { primary?: AttentionRequest; count: number } {
  const unresolved = requests.filter(
    (r) => r.sessionId === sessionId && statuses.includes(r.status)
  );
  if (unresolved.length === 0) return { count: 0 };
  for (const kind of priority) {
    const match = unresolved.find((u) => u.type === kind);
    if (match) return { primary: match, count: unresolved.length };
  }
  return { primary: unresolved[0], count: unresolved.length };
}
