import { test } from 'node:test';
import assert from 'node:assert/strict';

import { DEMO_WORKSPACE_SEED } from '../src/data/demoData';
import { ROOM_DEFINITIONS } from '../src/data/rooms';
import type { WorkspaceDataset } from '../src/types/agentHq';
import {
  addAgentReply,
  addUserMessage,
  applyPermissionDecision,
  applyResolveBlockedRequest,
  applyUserInputReply,
  applyWorkReviewDecision,
  buildInitialPanels,
  canApproveWorkItem,
  cloneDataset,
  getVisiblePanelLimit,
  markMessageDelivered,
  markRequestProcessing,
} from '../src/lib/workspace';
import { findRoomForTask } from '../src/lib/rooms';
import { buildSessionTranscript } from '../src/lib/transcript';
import { getCurrentViewSummary } from '../src/lib/viewSummary';

const CTX = { username: 'risdyanto', nowTime: '12:00', nowMs: 1_700_000_000_000 };

function seed(): WorkspaceDataset {
  return cloneDataset(DEMO_WORKSPACE_SEED);
}

function findSession(data: WorkspaceDataset, id: string) {
  return data.sessions.find((s) => s.id === id);
}

/* ---------- cloning / layout ---------- */

test('cloneDataset produces a deep copy', () => {
  const original = seed();
  const copy = cloneDataset(original);
  assert.deepEqual(copy, original);
  copy.sessions[0].timeline.pop();
  copy.attentionRequests[0].status = 'rejected';
  assert.notDeepEqual(copy, original);
});

test('buildInitialPanels picks active sessions up to maxCount and falls back to first sessions', () => {
  const panels = buildInitialPanels(seed(), 4);
  assert.equal(panels.length, 4);
  assert.ok(panels[0].panelId.includes(DEMO_WORKSPACE_SEED.sessions[0].id.slice(0, 8)));
  const ids = panels.map((p) => p.panelId);
  assert.equal(new Set(ids).size, ids.length);
});

test('getVisiblePanelLimit maps layouts', () => {
  assert.equal(getVisiblePanelLimit('focus'), 1);
  assert.equal(getVisiblePanelLimit('dual'), 2);
  assert.equal(getVisiblePanelLimit('quad'), 4);
  assert.equal(getVisiblePanelLimit('six'), 6);
});

/* ---------- permission ---------- */

test('markRequestProcessing sets processing and clears error', () => {
  const data = seed();
  data.attentionRequests[0].status = 'failed';
  data.attentionRequests[0].errorMessage = 'x';
  const next = markRequestProcessing(data, data.attentionRequests[0].id);
  const updated = next.attentionRequests.find((r) => r.id === data.attentionRequests[0].id);
  assert.equal(updated?.status, 'processing');
  assert.equal(updated?.errorMessage, undefined);
  // original untouched
  assert.equal(data.attentionRequests[0].status, 'failed');
});

test('applyPermissionDecision approved resolves request, keeps other sessions, marks session live when nothing pending', () => {
  const data = seed();
  const req = data.attentionRequests.find((r) => r.id === 'req-perm-prod-tests')!;
  const otherSessions = data.sessions.filter((s) => s.id !== req.sessionId).map((s) => s);

  const next = applyPermissionDecision(data, req.id, 'approved', CTX);
  const updatedReq = next.attentionRequests.find((r) => r.id === req.id)!;
  assert.equal(updatedReq.status, 'approved');
  assert.equal(updatedReq.resolvedBy, CTX.username);
  assert.equal(updatedReq.resolvedAt, CTX.nowTime);

  // other sessions untouched (same object references)
  for (const s of otherSessions) {
    assert.equal(findSession(next, s.id), s);
  }

  const session = findSession(next, req.sessionId)!;
  const stillPending = next.attentionRequests.some(
    (r) => r.sessionId === req.sessionId && r.status === 'pending'
  );
  assert.equal(session.status, stillPending ? 'needs-you' : 'live');
  // When nothing is unresolved, no stale in-progress label remains.
  assert.equal(session.workingLabel, stillPending ? session.workingLabel : undefined);

  const resolution = session.timeline.find(
    (t) => t.kind === 'resolution_record' && t.requestId === req.id
  );
  assert.ok(resolution && resolution.kind === 'resolution_record');
  assert.equal(resolution.decision, 'approved');
  const agent = session.timeline[session.timeline.length - 1];
  assert.equal(agent.kind, 'agent_message');
});

test('applyPermissionDecision rejected uses rejection wording', () => {
  const data = seed();
  const req = data.attentionRequests.find((r) => r.type === 'permission_required' && r.status === 'pending')!;
  const next = applyPermissionDecision(data, req.id, 'rejected', CTX);
  const session = findSession(next, req.sessionId)!;
  // No stale in-progress label remains once nothing is unresolved.
  assert.equal(session.workingLabel, undefined);
  const agentMsg = session.timeline[session.timeline.length - 1];
  assert.ok(agentMsg.kind === 'agent_message' && agentMsg.text.includes('ditolak'));
});

test('applyPermissionDecision unknown request returns prev', () => {
  const data = seed();
  assert.equal(applyPermissionDecision(data, 'nope', 'approved', CTX), data);
});

test('session remains needs-you when another pending request exists', () => {
  const data = seed();
  // Claude session has req-perm-prod-tests pending; add another pending request for it
  data.attentionRequests.push({
    id: 'extra-pending',
    sessionId: findSession(data, data.attentionRequests[0].sessionId)!.id,
    roomId: 'waiting',
    agentLabel: 'Claude',
    shortTag: 'EIFS',
    type: 'user_input_required',
    title: 'Q',
    description: 'Q',
    timestamp: 'Just now',
    status: 'pending',
  });
  const req = data.attentionRequests.find((r) => r.id === 'req-perm-prod-tests')!;
  const next = applyPermissionDecision(data, req.id, 'approved', CTX);
  const session = findSession(next, req.sessionId)!;
  assert.equal(session.status, 'needs-you');
});

/* ---------- user input ---------- */

test('applyUserInputReply resolves request and updates session status/summary', () => {
  const data = seed();
  const req = data.attentionRequests.find((r) => r.id === 'req-input-canary-window')!;
  const next = applyUserInputReply(data, req.id, 'Hold 10% canary (15m)', CTX);
  const updatedReq = next.attentionRequests.find((r) => r.id === req.id)!;
  assert.equal(updatedReq.status, 'resolved');
  assert.equal(updatedReq.userReply, 'Hold 10% canary (15m)');

  const session = findSession(next, req.sessionId)!;
  const stillPending = next.attentionRequests.some(
    (r) =>
      r.sessionId === req.sessionId &&
      (r.status === 'pending' || r.status === 'processing' || r.status === 'failed' || r.status === 'unknown')
  );
  assert.equal(session.status, stillPending ? 'needs-you' : 'live');
  assert.equal(session.lastActivitySummary, `Replied: "Hold 10% canary (15m)"`);
  assert.equal(session.lastActivityAt, 'Just now');

  const resolution = session.timeline.find(
    (t) => t.kind === 'resolution_record' && t.requestId === req.id
  );
  assert.ok(resolution && resolution.kind === 'resolution_record');
  assert.equal(resolution.decision, 'resolved');
  assert.equal(resolution.note, 'Hold 10% canary (15m)');
});

test('applyUserInputReply returns prev when already resolved', () => {
  const data = seed();
  const req = data.attentionRequests.find((r) => r.id === 'req-input-canary-window')!;
  const first = applyUserInputReply(data, req.id, 'x', CTX);
  assert.equal(applyUserInputReply(first, req.id, 'y', CTX), first);
});

/* ---------- blocked ---------- */

test('applyResolveBlockedRequest retry resolves, marks session, appends records', () => {
  const data = seed();
  const req = data.attentionRequests.find((r) => r.id === 'req-blocked-dataset')!;
  const next = applyResolveBlockedRequest(data, req.id, 'retry', CTX);
  const updatedReq = next.attentionRequests.find((r) => r.id === req.id)!;
  assert.equal(updatedReq.status, 'resolved');
  assert.equal(updatedReq.resolutionNote, 'Retry requested');

  const session = findSession(next, req.sessionId)!;
  assert.equal(session.status, 'live');
  assert.equal(session.lastActivitySummary, 'Retry requested');
  assert.equal(session.workingLabel, undefined);
});

test('applyResolveBlockedRequest dismiss clears working label', () => {
  const data = seed();
  const req = data.attentionRequests.find((r) => r.id === 'req-blocked-dataset')!;
  const next = applyResolveBlockedRequest(data, req.id, 'dismiss', CTX);
  const session = findSession(next, req.sessionId)!;
  assert.equal(session.workingLabel, undefined);
  assert.equal(session.lastActivitySummary, 'Blocked state dismissed');
});

test('applyResolveBlockedRequest rejects unknown or already-resolved requests', () => {
  const data = seed();
  assert.equal(applyResolveBlockedRequest(data, 'nope', 'retry', CTX), data);
  const req = data.attentionRequests.find((r) => r.id === 'req-blocked-dataset')!;
  req.status = 'resolved';
  assert.equal(applyResolveBlockedRequest(data, req.id, 'retry', CTX), data);
});

/* ---------- work review ---------- */

test('canApproveWorkItem enforces safeguards', () => {
  const data = seed();
  const wi = data.workItems.find((w) => w.id === 'WI-201')!;
  assert.equal(canApproveWorkItem(wi, data.account.username), true);
  assert.equal(canApproveWorkItem(wi, 'someone-else'), false);
  assert.equal(canApproveWorkItem({ ...wi, hasFailedTests: true }, data.account.username), false);
  assert.equal(canApproveWorkItem({ ...wi, evidenceIds: [] }, data.account.username), false);
  assert.equal(
    canApproveWorkItem(
      { ...wi, acceptanceCriteria: wi.acceptanceCriteria.map((c) => ({ ...c, verified: false })) },
      data.account.username
    ),
    false
  );
});

test('applyWorkReviewDecision rejects when not pending', () => {
  const data = seed();
  const wi = data.workItems.find((w) => w.reviewStatus === 'pending')!;
  wi.reviewStatus = 'approved';
  assert.equal(applyWorkReviewDecision(data, wi.id, 'rejected', undefined, CTX), data);
});

test('applyWorkReviewDecision blocks approval when safeguards fail', () => {
  const data = seed();
  const wi = data.workItems.find((w) => w.id === 'WI-204')!; // has an unverified criterion
  const next = applyWorkReviewDecision(data, wi.id, 'approved', undefined, CTX);
  assert.equal(next, data);
});

test('applyWorkReviewDecision approved happy path', () => {
  const data = seed();
  const wi = data.workItems.find((w) => w.id === 'WI-201')!;
  const next = applyWorkReviewDecision(data, wi.id, 'approved', undefined, CTX);

  const updatedWi = next.workItems.find((w) => w.id === wi.id)!;
  assert.equal(updatedWi.reviewStatus, 'approved');
  assert.equal(updatedWi.reviewedBy, CTX.username);

  const session = findSession(next, wi.sessionId)!;
  const resolution = session.timeline.find(
    (t) => t.kind === 'resolution_record' && t.requestId === wi.id
  );
  assert.ok(resolution && resolution.kind === 'resolution_record');
  assert.equal(resolution.decision, 'approved');
});

test('applyWorkReviewDecision changes_requested always allowed on pending, session follows pending requests', () => {
  const data = seed();
  const wi = data.workItems.find((w) => w.id === 'WI-204')!; // unverified criterion but not approving
  const next = applyWorkReviewDecision(data, wi.id, 'changes_requested', 'please verify', CTX);
  const updatedWi = next.workItems.find((w) => w.id === wi.id)!;
  assert.equal(updatedWi.reviewStatus, 'changes_requested');
  assert.equal(updatedWi.reviewNote, 'please verify');
});

/* ---------- messaging ---------- */

test('addUserMessage appends sending user message without touching permission requests', () => {
  const data = seed();
  const sessionId = data.sessions[0].id;
  const pendingBefore = data.attentionRequests.filter((r) => r.status === 'pending').length;
  const next = addUserMessage(data, sessionId, 'hello', 'msg-1', 'Today, 12:00');
  const session = findSession(next, sessionId)!;
  const msg = session.timeline[session.timeline.length - 1];
  assert.ok(msg.kind === 'user_message');
  assert.equal(msg.deliveryStatus, 'sending');
  assert.equal(msg.authorName, 'You');
  assert.equal(session.lastActivitySummary, 'hello');
  assert.equal(next.attentionRequests.filter((r) => r.status === 'pending').length, pendingBefore);
});

test('markMessageDelivered flips only matching message', () => {
  const data = seed();
  const sessionId = data.sessions[0].id;
  const withMsg = addUserMessage(data, sessionId, 'x', 'msg-1', 't');
  const next = markMessageDelivered(withMsg, sessionId, 'msg-1');
  const session = findSession(next, sessionId)!;
  const matching = session.timeline.find((t) => t.id === 'msg-1');
  assert.ok(matching?.kind === 'user_message' && matching.deliveryStatus === 'delivered');
});

test('addAgentReply appends agent message quoting user text', () => {
  const data = seed();
  const sessionId = data.sessions[0].id;
  const next = addAgentReply(data, sessionId, 'hello', 'agent-1');
  const session = findSession(next, sessionId)!;
  const msg = session.timeline[session.timeline.length - 1];
  assert.ok(msg.kind === 'agent_message');
  assert.ok(msg.text.includes('"hello"'));
  assert.equal(msg.authorName, session.agentName);
});

/* ---------- rooms / view summary / transcript ---------- */

test('findRoomForTask maps room labels to ids with waiting fallback', () => {
  assert.equal(findRoomForTask('DEVELOPMENT ROOM'), 'development');
  assert.equal(findRoomForTask('RESEARCH ROOM'), 'research');
  assert.equal(findRoomForTask('OPERATIONS ROOM'), 'operations');
  assert.equal(findRoomForTask('COMMAND CENTER'), 'command');
  assert.equal(findRoomForTask('PLANNING ROOM'), 'planning');
  assert.equal(findRoomForTask('WAITING AREA'), 'waiting');
  assert.equal(findRoomForTask('???'), 'waiting');
});

test('findRoomForTask maps every canonical room id, label, and shortLabel', () => {
  for (const room of ROOM_DEFINITIONS) {
    assert.equal(findRoomForTask(room.id), room.id, room.id);
    assert.equal(findRoomForTask(room.label), room.id, room.label);
    if (room.shortLabel) assert.equal(findRoomForTask(room.shortLabel), room.id, room.shortLabel);
  }
});

test('getCurrentViewSummary covers workspace modes', () => {
  const base = {
    topSection: 'command-center' as const,
    orgTab: 'overview' as const,
    workspaceTab: 'office' as const,
    splitView: true,
    inspectorOpen: true,
    commNavigatorOpen: true,
    multiAgentLayout: 'quad' as const,
  };
  assert.equal(getCurrentViewSummary(base), 'Split');
  assert.equal(getCurrentViewSummary({ ...base, inspectorOpen: false, splitView: false }), 'Full');
  assert.equal(getCurrentViewSummary({ ...base, workspaceTab: 'communication' }), '3-Col');
  assert.equal(
    getCurrentViewSummary({ ...base, workspaceTab: 'communication', commNavigatorOpen: false, inspectorOpen: false }),
    'Focus'
  );
  assert.equal(
    getCurrentViewSummary({ ...base, workspaceTab: 'communication', commNavigatorOpen: true, inspectorOpen: false }),
    'Split'
  );
  assert.equal(getCurrentViewSummary({ ...base, workspaceTab: 'multi-agent' }), 'Quad');
  assert.equal(getCurrentViewSummary({ ...base, workspaceTab: 'multi-agent', multiAgentLayout: 'six' }), 'Six');
  assert.equal(getCurrentViewSummary({ ...base, workspaceTab: 'multi-agent', multiAgentLayout: 'dual' }), 'Dual');
  assert.equal(getCurrentViewSummary({ ...base, workspaceTab: 'multi-agent', multiAgentLayout: 'focus' }), 'Focus');
  assert.equal(getCurrentViewSummary({ ...base, topSection: 'organization' }), 'Overview');
  assert.equal(getCurrentViewSummary({ ...base, topSection: 'organization', orgTab: 'people' }), 'People');
  assert.equal(getCurrentViewSummary({ ...base, topSection: 'organization', orgTab: 'agents' }), 'Agents');
});

test('buildSessionTranscript names file and serializes session', () => {
  const session = seed().sessions[0];
  const { filename, content } = buildSessionTranscript(session);
  const short = session.id.slice(0, 8);
  const name = (session.agentName ?? 'session').toLowerCase();
  assert.equal(filename, `agent-hq-${name}-${short}.json`);
  assert.deepEqual(JSON.parse(content), session);
});

test('request transformations reject mismatched request kinds', () => {
  const data = seed();
  const permissionReq = data.attentionRequests.find((r) => r.type === 'permission_required' && r.status === 'pending')!;
  const userInputReq = data.attentionRequests.find((r) => r.type === 'user_input_required' && r.status === 'pending')!;
  const blockedReq = data.attentionRequests.find((r) => r.type === 'execution_blocked' && r.status === 'pending')!;

  assert.equal(applyPermissionDecision(data, userInputReq.id, 'approved', CTX), data);
  assert.equal(applyUserInputReply(data, permissionReq.id, 'x', CTX), data);
  assert.equal(applyResolveBlockedRequest(data, permissionReq.id, 'retry', CTX), data);
  assert.equal(applyResolveBlockedRequest(data, permissionReq.id, 'retry', CTX).attentionRequests.find((r) => r.id === permissionReq.id)?.status, 'pending');
  assert.ok(blockedReq);
});

test('applyUserInputReply rejects closed statuses instead of reopening them', () => {
  for (const status of ['resolved', 'expired', 'approved', 'rejected', 'changes_requested'] as const) {
    const data = seed();
    const req = data.attentionRequests.find((r) => r.type === 'user_input_required')!;
    req.status = status;
    const next = applyUserInputReply(data, req.id, 'late reply', CTX);
    assert.equal(next, data, status);
  }
});

test('applyWorkReviewDecision rewrites only matching pending work_ready_for_review requests', () => {
  const data = seed();
  const wi = data.attentionRequests.find((r) => r.workItemId === 'WI-204' && r.type === 'work_ready_for_review')!;
  // add historical + wrong-type + extra matching pending entries in same session
  const sessionId = wi.sessionId;
  const template = { ...wi };
  data.attentionRequests.push(
    { ...template, id: 'hist-same', status: 'resolved' as const, resolvedBy: 'x' },
    { ...template, id: 'wrong-type', type: 'execution_failed' as const, status: 'failed' as const },
    { ...template, id: 'extra-pending', workItemId: 'OTHER-WI', status: 'pending' as const }
  );
  const next = applyWorkReviewDecision(data, 'WI-204', 'rejected', undefined, CTX);
  const originalMatch = next.attentionRequests.find((r) => r.id === wi.id)!;
  assert.equal(originalMatch.status, 'rejected');
  const hist = next.attentionRequests.find((r) => r.id === 'hist-same')!;
  assert.equal(hist.status, 'resolved');
  assert.equal(hist.resolvedBy, 'x');
  const wrong = next.attentionRequests.find((r) => r.id === 'wrong-type')!;
  assert.equal(wrong.status, 'failed');
  const extraPending = next.attentionRequests.find((r) => r.id === 'extra-pending')!;
  assert.equal(extraPending.status, 'pending');
  // session unaffected in unrelated ways
  assert.ok(sessionId);
});

test('concurrent same-session requests keep session needs-you until all are resolved', () => {
  const data = seed();
  const req = data.attentionRequests.find((r) => r.type === 'user_input_required' && r.status === 'pending')!;
  // second pending on same session
  const second = { ...req, id: 'second-input', question: 'Second?', type: 'user_input_required' as const };
  data.attentionRequests.push(second);
  const afterFirst = applyUserInputReply(data, req.id, 'a', { ...CTX, nowMs: CTX.nowMs + 1 });
  const sessionAfterFirst = findSession(afterFirst, req.sessionId)!;
  assert.equal(sessionAfterFirst.status, 'needs-you');
  const afterSecond = applyUserInputReply(afterFirst, second.id, 'b', { ...CTX, nowMs: CTX.nowMs + 2 });
  const sessionAfterSecond = findSession(afterSecond, req.sessionId)!;
  assert.equal(sessionAfterSecond.status, 'live');
  // timeline ids unique
  const ids = sessionAfterSecond.timeline.map((t) => t.id);
  assert.equal(new Set(ids).size, ids.length);
});

test('timeline ids include request identity for concurrent work in one session', () => {
  const data = seed();
  const req = data.attentionRequests.find((r) => r.type === 'user_input_required' && r.status === 'pending')!;
  const second = { ...req, id: 'second-input', status: 'pending' as const };
  data.attentionRequests.push(second);
  const afterFirst = applyUserInputReply(data, req.id, 'a', CTX);
  const afterSecond = applyUserInputReply(afterFirst, second.id, 'b', CTX);
  const session = findSession(afterSecond, req.sessionId)!;
  const ids = session.timeline.map((t) => t.id);
  assert.equal(new Set(ids).size, ids.length, 'no duplicate timeline ids');
});
