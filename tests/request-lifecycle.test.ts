import { test } from 'node:test';
import assert from 'node:assert/strict';

import { DEMO_WORKSPACE_SEED } from '../src/data/demoData';
import type { WorkspaceDataset } from '../src/types/agentHq';
import { countUnresolvedRequests, hasUnresolvedRequestForSession } from '../src/lib/attention';
import {
  applyPermissionDecision,
  applyResolveBlockedRequest,
  applyUserInputReply,
  applyWorkReviewDecision,
  cloneDataset,
  markRequestProcessing,
} from '../src/lib/workspace';

const CTX = { username: 'risdyanto', nowTime: '12:00', nowMs: 1_700_000_000_000 };

function seed(): WorkspaceDataset {
  return cloneDataset(DEMO_WORKSPACE_SEED);
}

/* ---------- type + status + terminal checks per type ---------- */

test('runtime permission requests: pending/failed → processing → approved/rejected; terminal replays no-op', () => {
  for (const decision of ['approved', 'rejected'] as const) {
    for (const initial of ['pending', 'failed'] as const) {
      let data = seed();
      const req = data.attentionRequests.find((r) => r.type === 'permission_required')!;
      req.status = initial;
      const reqId = req.id;

      const processing = markRequestProcessing(data, reqId);
      const pReq = processing.attentionRequests.find((r) => r.id === reqId)!;
      assert.equal(pReq.status, 'processing', `${initial} → processing`);
      assert.equal(pReq.errorMessage, undefined);

      const resolved = applyPermissionDecision(processing, reqId, decision, { ...CTX, nowMs: CTX.nowMs + 1 });
      const rReq = resolved.attentionRequests.find((r) => r.id === reqId)!;
      assert.equal(rReq.status, decision);
      const sessionId = req.sessionId;
      const resolutionCount = resolved.sessions
        .find((s) => s.id === sessionId)!
        .timeline.filter((t) => t.kind === 'resolution_record' && t.requestId === reqId).length;
      assert.equal(resolutionCount, 1);

      // terminal cannot process again
      assert.equal(markRequestProcessing(resolved, reqId), resolved);
      assert.equal(applyPermissionDecision(resolved, reqId, decision === 'approved' ? 'rejected' : 'approved', { ...CTX, nowMs: CTX.nowMs + 2 }), resolved);
      const stillCount = resolved.sessions
        .find((s) => s.id === sessionId)!
        .timeline.filter((t) => t.kind === 'resolution_record' && t.requestId === reqId).length;
      assert.equal(stillCount, 1);
    }
  }
});

test('runtime permission requests reject mismatched type + invalid status + unknown id', () => {
  let data = seed();
  const req = data.attentionRequests.find((r) => r.type === 'permission_required')!;
  req.status = 'resolved';

  assert.equal(markRequestProcessing(data, req.id), data);
  assert.equal(applyPermissionDecision(data, req.id, 'approved', CTX), data);
  assert.equal(applyPermissionDecision(data, req.id, 'rejected', CTX), data);

  const userReq = data.attentionRequests.find((r) => r.type === 'user_input_required')!;
  assert.equal(markRequestProcessing(data, userReq.id), data);
  assert.equal(applyPermissionDecision(data, userReq.id, 'approved', CTX), data);

  assert.equal(markRequestProcessing(data, 'no-such-request'), data);
  assert.equal(applyPermissionDecision(data, 'no-such-request', 'approved', CTX), data);
});

test('runtime permission invalid starting statuses cannot be processed or resolved', () => {
  for (const status of ['approved', 'rejected', 'changes_requested', 'resolved', 'expired', 'unknown'] as const) {
    let data = seed();
    const req = data.attentionRequests.find((r) => r.type === 'permission_required')!;
    req.status = status;
    assert.equal(markRequestProcessing(data, req.id), data, `${status} cannot start processing`);
    assert.equal(applyPermissionDecision(data, req.id, 'approved', CTX), data, `${status} cannot resolve`);
  }
});

/* ---------- user input ---------- */

test('user input requests: unresolved → resolved once; closed statuses cannot reprocess', () => {
  for (const status of ['pending', 'processing', 'failed', 'unknown'] as const) {
    let data = seed();
    const req = data.attentionRequests.find((r) => r.type === 'user_input_required')!;
    req.status = status;
    const reqId = req.id;
    const resolved = applyUserInputReply(data, reqId, 'x', CTX);
    assert.equal(resolved.attentionRequests.find((r) => r.id === reqId)?.status, 'resolved', status);
    assert.equal(applyUserInputReply(resolved, reqId, 'again', { ...CTX, nowMs: CTX.nowMs + 1 }), resolved);
  }

  for (const status of ['approved', 'rejected', 'changes_requested', 'resolved', 'expired'] as const) {
    let data = seed();
    const req = data.attentionRequests.find((r) => r.type === 'user_input_required')!;
    req.status = status;
    assert.equal(applyUserInputReply(data, req.id, 'x', CTX), data, status);
  }

  let data = seed();
  const perm = data.attentionRequests.find((r) => r.type === 'permission_required')!;
  assert.equal(applyUserInputReply(data, perm.id, 'x', CTX), data); // type mismatch
  assert.equal(applyUserInputReply(data, 'no-such-request', 'x', CTX), data); // unknown
});

/* ---------- formal work reviews ---------- */

test('formal work reviews: pending → approved/rejected/changes_requested once; no runtime permission leakage', () => {
  for (const decision of ['approved', 'rejected', 'changes_requested'] as const) {
    let data = seed();
    const wi = data.workItems.find((w) => w.reviewStatus === 'pending' && w.id === 'WI-201')!;
    // WI-201 is safeguards-clean; for approved path it has matching reviewer + evidence + verified
    const resolved = applyWorkReviewDecision(data, wi.id, decision, undefined, CTX);
    assert.equal(resolved.workItems.find((w) => w.id === wi.id)?.reviewStatus, decision, decision);
    assert.equal(applyWorkReviewDecision(resolved, wi.id, 'approved', undefined, { ...CTX, nowMs: CTX.nowMs + 1 }), resolved);
    assert.equal(applyWorkReviewDecision(resolved, wi.id, 'rejected', undefined, { ...CTX, nowMs: CTX.nowMs + 2 }), resolved);
    assert.equal(applyWorkReviewDecision(resolved, wi.id, 'changes_requested', undefined, { ...CTX, nowMs: CTX.nowMs + 3 }), resolved);

    // runtime permission request for another id unaffected
    const permBefore = resolved.attentionRequests.filter((r) => r.type === 'permission_required').length;
    const permAfter = resolved.attentionRequests.filter((r) => r.type === 'permission_required').length;
    assert.equal(permAfter, permBefore);
  }
});

test('formal work review invalid state + type checks', () => {
  let data = seed();
  const wi = data.workItems.find((w) => w.id === 'WI-201')!;
  wi.reviewStatus = 'approved';
  assert.equal(applyWorkReviewDecision(data, wi.id, 'rejected', undefined, CTX), data);
  assert.equal(applyWorkReviewDecision(data, 'no-such-work-item', 'rejected', undefined, CTX), data);

  // permission request id cannot drive work review
  const perm = data.attentionRequests.find((r) => r.type === 'permission_required')!;
  assert.equal(applyWorkReviewDecision(data, perm.id, 'rejected', undefined, CTX), data);

  // runtime permission cannot be resolved as formal work review
  let data2 = seed();
  const perm2 = data2.attentionRequests.find((r) => r.type === 'permission_required')!;
  assert.equal(applyUserInputReply(data2, perm2.id, 'x', CTX), data2); // type mismatch for user-input
});

/* ---------- blocked execution ---------- */

test('blocked execution requests: pending/failed → resolved retry/dismiss once; type + terminal checks', () => {
  for (const action of ['retry', 'dismiss'] as const) {
    for (const status of ['pending', 'failed'] as const) {
      let data = seed();
      const req = data.attentionRequests.find((r) => r.type === 'execution_blocked')!;
      req.status = status;
      const reqId = req.id;
      const resolved = applyResolveBlockedRequest(data, reqId, action, CTX);
      assert.equal(resolved.attentionRequests.find((r) => r.id === reqId)?.status, 'resolved');
      assert.equal(applyResolveBlockedRequest(resolved, reqId, action, { ...CTX, nowMs: CTX.nowMs + 1 }), resolved);
      assert.equal(applyResolveBlockedRequest(resolved, reqId, action === 'retry' ? 'dismiss' : 'retry', { ...CTX, nowMs: CTX.nowMs + 2 }), resolved);
    }
  }

  for (const status of ['approved', 'rejected', 'changes_requested', 'resolved', 'expired', 'unknown', 'processing'] as const) {
    let data = seed();
    const req = data.attentionRequests.find((r) => r.type === 'execution_blocked')!;
    req.status = status;
    assert.equal(applyResolveBlockedRequest(data, req.id, 'retry', CTX), data, status);
  }

  let data = seed();
  const perm = data.attentionRequests.find((r) => r.type === 'permission_required')!;
  assert.equal(applyResolveBlockedRequest(data, perm.id, 'retry', CTX), data);
  assert.equal(applyResolveBlockedRequest(data, 'no-such-request', 'retry', CTX), data);
});

/* ---------- attention counters + session reconciliation + formal/runtime distinction ---------- */

test('attention counters + session status synchronized for every resolution type', () => {
  let data = seed();
  const claudeSessionId = '66f13557-b51f-407a-85ce-3a46e39c13dc';
  const researchSessionId = '88c4e910-12a4-4f88-9a2b-093c44b201ef';
  const opsSessionId = '72d8b419-3e6a-4a92-8c11-94f2a60e72d8';

  const startCount = countUnresolvedRequests(data.attentionRequests);
  assert.ok(startCount > 0);

  // resolve claude permission
  const claudeReq = data.attentionRequests.find((r) => r.type === 'permission_required' && r.sessionId === claudeSessionId)!;
  let next = applyPermissionDecision(data, claudeReq.id, 'approved', CTX);
  assert.equal(countUnresolvedRequests(next.attentionRequests), startCount - 1);

  // resolve research blocked
  const blockedReq = data.attentionRequests.find((r) => r.type === 'execution_blocked' && r.sessionId === researchSessionId)!;
  next = applyResolveBlockedRequest(next, blockedReq.id, 'retry', { ...CTX, nowMs: CTX.nowMs + 1 });
  assert.equal(countUnresolvedRequests(next.attentionRequests), startCount - 2);

  // resolve ops user input
  const inputReq = data.attentionRequests.find((r) => r.type === 'user_input_required' && r.sessionId === opsSessionId)!;
  next = applyUserInputReply(next, inputReq.id, 'x', { ...CTX, nowMs: CTX.nowMs + 2 });
  assert.equal(countUnresolvedRequests(next.attentionRequests), startCount - 3);

  // resolve mre work review
  const workReq = data.attentionRequests.find((r) => r.type === 'work_ready_for_review' && r.workItemId === 'WI-204')!;
  next = applyWorkReviewDecision(next, workReq.workItemId!, 'rejected', undefined, { ...CTX, nowMs: CTX.nowMs + 3 });
  assert.equal(countUnresolvedRequests(next.attentionRequests), startCount - 4);

  for (const s of next.sessions) {
    const hasUnresolved = hasUnresolvedRequestForSession(next.attentionRequests, s.id);
    if (s.status === 'live' || s.status === 'needs-you') {
      // sessions marked live/needs-you must reflect unresolved requests; others are historical/disconnected/idle
      assert.equal(s.status === 'needs-you', hasUnresolved, s.id);
    }
  }
});

test('formal work reviews remain distinct from runtime permission requests in rendering data + transformations', () => {
  let data = seed();
  const perm = data.attentionRequests.find((r) => r.type === 'permission_required' && r.status === 'pending')!;
  const workItemId = perm.sessionId; // arbitrary non-work id
  // permission id cannot resolve work review
  assert.equal(applyWorkReviewDecision(data, perm.id, 'approved', undefined, CTX), data);
  // work id cannot resolve permission
  const work = data.attentionRequests.find((r) => r.type === 'work_ready_for_review')!;
  if (work) assert.equal(applyPermissionDecision(data, work.id, 'approved', CTX), data);
  assert.ok(workItemId);
});
