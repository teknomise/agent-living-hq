import { test } from 'node:test';
import assert from 'node:assert/strict';

import { DEMO_WORKSPACE_SEED } from '../src/data/demoData';
import type { WorkspaceDataset } from '../src/types/agentHq';
import {
  addAgentReply,
  addUserMessage,
  applyPermissionDecision,
  cloneDataset,
  markMessageDelivered,
} from '../src/lib/workspace';

function seed(): WorkspaceDataset {
  return cloneDataset(DEMO_WORKSPACE_SEED);
}

function sessionOf(data: WorkspaceDataset, sessionId: string) {
  return data.sessions.find((s) => s.id === sessionId)!;
}

function addMsg(
  data: WorkspaceDataset,
  sessionId: string,
  id: string,
  text: string,
  eventMs = 100
) {
  return addUserMessage(data, sessionId, text, id, `Today, ${id}`, eventMs);
}

/* ---------- concurrent + session isolation ---------- */

test('two concurrent sends in one session retain stable unique identities; no message dropped', () => {
  const data = seed();
  const sessionId = data.sessions[0].id;
  const a = addMsg(data, sessionId, 'user-a', 'A', 100);
  const both = addMsg(a, sessionId, 'user-b', 'B', 101);

  const session = sessionOf(both, sessionId);
  const userMsgs = session.timeline.filter((t) => t.kind === 'user_message' && (t.id === 'user-a' || t.id === 'user-b'));
  assert.equal(userMsgs.length, 2);
  const ids = session.timeline.map((t) => t.id);
  assert.equal(new Set(ids).size, ids.length);
  const msgA = session.timeline.find((t) => t.id === 'user-a');
  const msgB = session.timeline.find((t) => t.id === 'user-b');
  assert.ok(msgA?.kind === 'user_message' && msgA.deliveryStatus === 'sending');
  assert.ok(msgB?.kind === 'user_message' && msgB.deliveryStatus === 'sending');
  assert.equal(session.lastActivitySummary, 'B'); // latest event wins
  assert.equal(session.lastActivityEventMs, 101);
});

test('duplicate message identity in same session is ignored; identical ids across sessions are independent', () => {
  const data = seed();
  const [s1, s2] = data.sessions;
  const first = addMsg(data, s1.id, 'shared-id', 'A', 100);
  const dup = addMsg(first, s1.id, 'shared-id', 'DUP', 101);
  assert.equal(dup, first); // duplicate update attempt returns prev

  const independent = addMsg(first, s2.id, 'shared-id', 'B', 102);
  const in1 = sessionOf(independent, s1.id).timeline.filter((t) => t.id === 'shared-id');
  const in2 = sessionOf(independent, s2.id).timeline.filter((t) => t.id === 'shared-id');
  assert.equal(in1.length, 1);
  assert.equal(in2.length, 1);
  const m1 = in1[0];
  const m2 = in2[0];
  assert.ok(m1.kind === 'user_message' && m1.text === 'A');
  assert.ok(m2.kind === 'user_message' && m2.text === 'B');
});

test('independent sends across multiple sessions never modify other sessions', () => {
  const data = seed();
  const [s1, s2, ...rest] = data.sessions;
  const othersBefore = new Map(rest.map((s) => [s.id, s]));
  const s1Snapshot = { ...s1 };

  let next = addMsg(data, s1.id, 'x1', 'to s1', 100);
  next = addMsg(next, s2.id, 'x2', 'to s2', 200);

  const after1 = sessionOf(next, s1.id);
  const after2 = sessionOf(next, s2.id);
  assert.equal(after1.lastActivitySummary, 'to s1'); // s1 last event=100; s2 on s2 only
  assert.equal(after2.lastActivitySummary, 'to s2');
  // s1's lastActivityEventMs still 100; s2 independent 200; no cross writes
  assert.equal(after1.lastActivityEventMs, 100);
  assert.equal(after2.lastActivityEventMs, 200);
  for (const [id, before] of othersBefore) assert.deepEqual(sessionOf(next, id), before);
  assert.ok(s1Snapshot.id === s1.id);
});

/* ---------- out-of-order + delayed ---------- */

test('out-of-order delivery updates target only the correct message + session; duplicates are no-ops', () => {
  let data = seed();
  const [s1, s2] = data.sessions;
  data = addMsg(data, s1.id, 'a', 'A', 100);
  data = addMsg(data, s1.id, 'b', 'B', 101);
  data = addMsg(data, s2.id, 'a', 'A-other', 102);

  // B delivers first (out-of-order)
  const bFirst = markMessageDelivered(data, s1.id, 'b');
  const s1b = sessionOf(bFirst, s1.id);
  const findA1 = s1b.timeline.find((t) => t.id === 'a');
  const findB1 = s1b.timeline.find((t) => t.id === 'b');
  assert.ok(findA1?.kind === 'user_message' && findA1.deliveryStatus === 'sending');
  assert.ok(findB1?.kind === 'user_message' && findB1.deliveryStatus === 'delivered');
  // same id in s2 unaffected
  const s2a = sessionOf(bFirst, s2.id).timeline.find((t) => t.id === 'a');
  assert.ok(s2a?.kind === 'user_message' && s2a.deliveryStatus === 'sending');

  // A delivers later (correct id) in s1 only
  const aLater = markMessageDelivered(bFirst, s1.id, 'a');
  const s1a = sessionOf(aLater, s1.id).timeline.find((t) => t.id === 'a');
  assert.ok(s1a?.kind === 'user_message' && s1a.deliveryStatus === 'delivered');

  // duplicate updates return prev; cannot overwrite delivered
  assert.equal(markMessageDelivered(aLater, s1.id, 'a'), aLater);
  assert.equal(markMessageDelivered(aLater, s1.id, 'a'), aLater);
});

test('cannot regress delivery status on sending-only transition', () => {
  let data = seed();
  const sessionId = data.sessions[0].id;
  data = addMsg(data, sessionId, 'x', 'X', 100);
  data = markMessageDelivered(data, sessionId, 'x');

  // No API resets delivered→sending; duplicate delivered→delivered no-op
  assert.equal(markMessageDelivered(data, sessionId, 'x'), data);

  // A pre-existing non-sending status is not forcibly converted
  const withFailed = seed();
  const session = sessionOf(withFailed, sessionId);
  session.timeline.push({ id: 'f', kind: 'user_message', authorName: 'You', text: 'F', deliveryStatus: 'failed' });
  assert.equal(markMessageDelivered(withFailed, sessionId, 'f'), withFailed);
});

test('stale events append transcript but cannot regress lastActivity or summary', () => {
  let data = seed();
  const sessionId = data.sessions[0].id;
  data = addMsg(data, sessionId, 'u1', 'U1', 100);
  data = addAgentReply(data, sessionId, 'U1', 'a1', 200); // summary=agent
  const sessionAfterAgent = sessionOf(data, sessionId);
  const agentSummary = sessionAfterAgent.lastActivitySummary;

  // stale user event at 150 arrives after event at 200
  const withStaleUser = addMsg(data, sessionId, 'u-stale', 'U-stale', 150);
  const s = sessionOf(withStaleUser, sessionId);
  assert.ok(s.timeline.some((t) => t.id === 'u-stale')); // transcript appended
  assert.equal(s.lastActivitySummary, agentSummary); // summary not regressed
  assert.equal(s.lastActivityAt, 'Just now');
  assert.equal(s.lastActivityEventMs, 200);

  // stale agent at 180 arrives after event at 200
  const withStaleAgent = addAgentReply(withStaleUser, sessionId, 'U1', 'a-stale', 180);
  const s2 = sessionOf(withStaleAgent, sessionId);
  assert.ok(s2.timeline.some((t) => t.id === 'a-stale'));
  assert.equal(s2.lastActivitySummary, agentSummary);
  assert.equal(s2.lastActivityEventMs, 200);
});

test('delayed agent messages are uniquely retained; session activity only updates for matching session', () => {
  let data = seed();
  const [s1, s2] = data.sessions;
  data = addMsg(data, s1.id, 'u-a', 'A', 100); // event 100
  data = addMsg(data, s1.id, 'u-b', 'B', 200); // event 200 on s1
  // delayed agent for A at 250 arrives after B user at 200 but before B agent at 300
  data = addAgentReply(data, s1.id, 'A', 'a-reply', 250);
  let s1After = sessionOf(data, s1.id);
  assert.ok(s1After.timeline.some((t) => t.id === 'a-reply'));
  assert.equal(s1After.lastActivitySummary?.includes('"A"'), true);
  assert.equal(s1After.lastActivityEventMs, 250);

  // now B agent at 300
  data = addAgentReply(data, s1.id, 'B', 'b-reply', 300);
  s1After = sessionOf(data, s1.id);
  const agentReplies = s1After.timeline.filter((t) => t.kind === 'agent_message' && (t.id === 'a-reply' || t.id === 'b-reply'));
  assert.equal(agentReplies.length, 2); // none dropped; append order by processing order
  assert.equal(s1After.lastActivitySummary?.includes('"B"'), true);

  // s2 unaffected
  const s2After = sessionOf(data, s2.id);
  assert.notEqual(s2After.lastActivitySummary, s1After.lastActivitySummary);
});

test('agent message timestamps are emitted; user message timestamps preserved', () => {
  let data = seed();
  const sessionId = data.sessions[0].id;
  data = addMsg(data, sessionId, 'u', 'U', 100);
  const withAgent = addAgentReply(data, sessionId, 'U', 'a', 200, 'Today, 12:34');

  const user = sessionOf(withAgent, sessionId).timeline.find((t) => t.id === 'u');
  const agent = sessionOf(withAgent, sessionId).timeline.find((t) => t.id === 'a');
  assert.ok(user?.kind === 'user_message' && user.timestamp === 'Today, u');
  assert.ok(agent?.kind === 'agent_message' && agent.timestamp === 'Today, 12:34');
});

/* ---------- permission interleaving + request terminal safeguards ---------- */

test('permission-related updates interleaved with conversation activity stay session-scoped + monotonic', () => {
  let data = seed();
  const claudeSessionId = '66f13557-b51f-407a-85ce-3a46e39c13dc';
  const otherSessionId = data.sessions.find((s) => s.id !== claudeSessionId)!.id;

  data = addMsg(data, claudeSessionId, 'u1', 'hello', 100);
  data = addMsg(data, otherSessionId, 'u2', 'elsewhere', 110);

  const permReq = data.attentionRequests.find((r) => r.id === 'req-perm-prod-tests')!;
  const next = applyPermissionDecision(data, permReq.id, 'approved', {
    username: data.account.username,
    nowTime: '12:00',
    nowMs: 150,
  });

  // permission request updated on claude session; other session message untouched
  assert.equal(sessionOf(next, otherSessionId).timeline.find((t) => t.id === 'u2')?.kind, 'user_message');
  const claude = sessionOf(next, claudeSessionId);
  assert.ok(claude.timeline.some((t) => t.kind === 'resolution_record' && t.requestId === permReq.id));
  assert.equal(claude.lastActivityEventMs, 150); // permission event newer than user at 100
  assert.equal(sessionOf(next, otherSessionId).lastActivityEventMs, 110);

  // terminal re-application returns prev + no duplicate resolution records
  const again = applyPermissionDecision(next, permReq.id, 'rejected', {
    username: data.account.username,
    nowTime: '12:01',
    nowMs: 200,
  });
  assert.equal(again, next);
  const resolutionCount = sessionOf(again, claudeSessionId).timeline.filter(
    (t) => t.kind === 'resolution_record' && t.requestId === permReq.id
  ).length;
  assert.equal(resolutionCount, 1);
});

/* ---------- unknown identifiers ---------- */

test('unknown message id returns prev; unknown session id returns prev', () => {
  let data = seed();
  const sessionId = data.sessions[0].id;
  data = addMsg(data, sessionId, 'x', 'X', 100);

  assert.equal(markMessageDelivered(data, sessionId, 'no-such-msg'), data);
  assert.equal(markMessageDelivered(data, 'no-such-session', 'x'), data);
  assert.equal(markMessageDelivered(data, sessionId, ''), data);

  // add to unknown session/id handling
  assert.equal(addUserMessage(data, 'no-such-session', 'X', 'x', 't', 100), data); // duplicate check can't short-circuit; session missing
  assert.equal(addUserMessage(data, 'no-such-session', 'Y', 'y', 't', 100), data);
  assert.equal(addAgentReply(data, 'no-such-session', 'X', 'a', 100), data);

  const before = sessionOf(data, sessionId).timeline.length;
  const after = markMessageDelivered(data, sessionId, 'no-such-msg');
  assert.equal(sessionOf(after, sessionId).timeline.length, before);
});
