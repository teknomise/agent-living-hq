import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  ATTENTION_TYPE_PRIORITY,
  UNRESOLVED_REQUEST_STATUSES,
  countPendingWorkReviews,
  countUnresolvedRequests,
  getPendingWorkReviews,
  getPrimaryAttention,
  getReviewedWorkItems,
  getUnresolvedRequests,
  getUnresolvedRequestsForSession,
  hasUnresolvedRequestForSession,
  isUnresolvedStatus,
} from '../src/lib/attention';
import type { AttentionRequest } from '../src/types/agentHq';

function req(partial: Partial<AttentionRequest> & { id: string }): AttentionRequest {
  return {
    sessionId: 's1',
    roomId: 'waiting',
    agentLabel: 'Agent',
    shortTag: 'A',
    type: 'permission_required',
    title: 'T',
    description: 'D',
    timestamp: 'Just now',
    status: 'pending',
    ...partial,
  };
}

test('unresolved statuses cover pending/processing/failed/unknown', () => {
  for (const status of ['pending', 'processing', 'failed', 'unknown'] as const) {
    assert.equal(isUnresolvedStatus(status), true);
  }
  for (const status of ['approved', 'rejected', 'changes_requested', 'resolved', 'expired'] as const) {
    assert.equal(isUnresolvedStatus(status), false);
  }
  assert.deepEqual(
    [...UNRESOLVED_REQUEST_STATUSES].sort(),
    ['failed', 'pending', 'processing', 'unknown']
  );
});

test('getUnresolvedRequests filters to unresolved', () => {
  const requests = [
    req({ id: '1', status: 'pending' }),
    req({ id: '2', status: 'resolved' }),
    req({ id: '3', status: 'failed' }),
    req({ id: '4', status: 'approved' }),
  ];
  assert.deepEqual(getUnresolvedRequests(requests).map((r) => r.id), ['1', '3']);
  assert.equal(countUnresolvedRequests(requests), 2);
});

test('session scoping filters by sessionId', () => {
  const requests = [
    req({ id: '1', sessionId: 'a', status: 'pending' }),
    req({ id: '2', sessionId: 'b', status: 'pending' }),
    req({ id: '3', sessionId: 'a', status: 'resolved' }),
  ];
  assert.deepEqual(getUnresolvedRequestsForSession(requests, 'a').map((r) => r.id), ['1']);
  assert.equal(hasUnresolvedRequestForSession(requests, 'a'), true);
  assert.equal(hasUnresolvedRequestForSession(requests, 'b'), true);
  assert.equal(hasUnresolvedRequestForSession(requests, 'zzz'), false);
});

test('getPrimaryAttention returns highest-priority type with total count', () => {
  const requests = [
    req({ id: '1', type: 'execution_failed' }),
    req({ id: '2', type: 'permission_required' }),
    req({ id: '3', type: 'execution_blocked' }),
    req({ id: '4', sessionId: 'other', type: 'permission_required' }),
    req({ id: '5', status: 'resolved', type: 'permission_required' }),
  ];
  const result = getPrimaryAttention(requests, 's1');
  assert.equal(result.primary?.id, '2');
  assert.equal(result.count, 3);
  assert.deepEqual(ATTENTION_TYPE_PRIORITY[0], 'permission_required');
});

test('getPrimaryAttention empty session', () => {
  assert.deepEqual(getPrimaryAttention([req({ id: '1', sessionId: 'x' })], 's1'), { count: 0 });
});

test('getPrimaryAttention respects custom status set (office semantics)', () => {
  const requests = [req({ id: '1', status: 'unknown' })];
  assert.equal(getPrimaryAttention(requests, 's1').primary?.id, '1');
  assert.deepEqual(
    getPrimaryAttention(requests, 's1', ['pending', 'processing', 'failed']),
    { count: 0 }
  );
});

test('work review helpers split pending vs history', () => {
  const base = {
    sessionId: 's',
    assignmentId: 'a',
    title: 't',
    revision: 'r',
    assignedReviewer: 'u',
    acceptanceCriteria: [],
    evidenceIds: [],
    evidenceSummary: '',
    executionState: 'ready_for_review' as const,
  };
  const items = [
    { ...base, id: 'WI-1', reviewStatus: 'pending' as const },
    { ...base, id: 'WI-2', reviewStatus: 'approved' as const },
    { ...base, id: 'WI-3', reviewStatus: 'changes_requested' as const },
  ];
  assert.deepEqual(getPendingWorkReviews(items).map((w) => w.id), ['WI-1']);
  assert.deepEqual(getReviewedWorkItems(items).map((w) => w.id), ['WI-2', 'WI-3']);
  assert.equal(countPendingWorkReviews(items), 1);
});
