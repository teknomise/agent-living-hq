import { authAfterFailedCheck } from '../src/lib/api';
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  applyFrame,
  applyPage,
  answerOrder,
  detailSignature,
  emptyWorkspace,
  keepNewer,
  mergeSession,
  orderedSessions,
} from '../src/lib/workspaceStream';
import type { ServerSession } from '../src/lib/api';
import { toAgentSession } from '../src/lib/runtimeSessions';

const counts = (total: number, needs_you = 0) => ({
  total, working: 0, queued: 0, disturbed: 0, needs_you, needs_you_sessions: needs_you,
});

function summary(id: string, over: Partial<ServerSession> = {}): ServerSession {
  return {
    id, workspace_id: 'w1', workspace_name: 'ws', runtime: 'opencode', native_session_id: null,
    model: null, status: 'running', title: id, created_ms: 1000, last_activity_ms: 1000,
    event_cursor: 0, registry_rev: 1, attention: [], ...over,
  };
}

const snapshot = (sessions: ServerSession[], seq = 1) => ({
  kind: 'snapshot', seq, sessions, next: null, counts: counts(sessions.length),
  attention: { items: [] }, executor: 'responsive',
});

const live = (sessions: ServerSession[]) => applyFrame(emptyWorkspace(), snapshot(sessions)).state;

test('a snapshot replaces everything and marks the state live', () => {
  const { state, resync } = applyFrame(emptyWorkspace(), snapshot([summary('a'), summary('b')]));
  assert.equal(resync, false);
  assert.equal(state.link, 'live');
  assert.deepEqual(Object.keys(state.sessions).sort(), ['a', 'b']);
  const next = applyFrame(state, snapshot([summary('c')])).state;
  assert.deepEqual(Object.keys(next.sessions), ['c']);
});

test('T06 a repeated frame changes nothing', () => {
  const state = live([summary('a')]);
  const delta = { kind: 'delta', seq: 2, sessions: [summary('b')], counts: counts(2) };
  const once = applyFrame(state, delta).state;
  const twice = applyFrame(once, delta);
  assert.equal(twice.state, once);
  assert.equal(twice.resync, false);
  assert.equal(Object.keys(twice.state.sessions).length, 2);
});

test('T07 an older revision of a session never replaces a newer one', () => {
  const state = live([summary('a', { registry_rev: 7, status: 'completed' })]);
  const late = { kind: 'delta', seq: 2, sessions: [summary('a', { registry_rev: 6, status: 'running' })] };
  assert.equal(applyFrame(state, late).state.sessions.a.status, 'completed');
});

test('T09 a missing number asks for a new snapshot and applies nothing', () => {
  const state = live([summary('a')]);
  const jumped = applyFrame(state, { kind: 'delta', seq: 3, sessions: [summary('b')] });
  assert.equal(jumped.resync, true);
  assert.equal(jumped.state.sessions.b, undefined);
  assert.equal(jumped.state.link, 'stale');
  const early = applyFrame(emptyWorkspace(), { kind: 'delta', seq: 2, sessions: [] });
  assert.equal(early.resync, true);
});

test('T08 the snapshot after a reconnect starts a new numbering', () => {
  let state = live([summary('a')]);
  state = applyFrame(state, { kind: 'delta', seq: 2, counts: counts(1, 1) }).state;
  state = { ...state, link: 'stale' };
  state = applyFrame(state, snapshot([summary('a', { status: 'completed', registry_rev: 2 })])).state;
  assert.equal(state.link, 'live');
  assert.equal(state.seq, 1);
  assert.equal(state.sessions.a.status, 'completed');
  assert.equal(state.counts?.needs_you, 0);
});

test('pings and unknown frames do not change the state', () => {
  const state = live([summary('a')]);
  assert.equal(applyFrame(state, { kind: 'ping' }).state, state);
  assert.equal(applyFrame(state, null).state, state);
});

test('a page adds older sessions and does not overwrite what the stream told', () => {
  const state = live([summary('a', { registry_rev: 5, status: 'completed' })]);
  const next = applyPage(state, {
    sessions: [summary('a', { registry_rev: 4 }), summary('old', { created_ms: 10 })],
    next: null,
    counts: counts(2),
  });
  assert.equal(next.sessions.a.status, 'completed');
  assert.deepEqual(orderedSessions(next).map((s) => s.id), ['a', 'old']);
});

const attempt = (phase: string, terminal: boolean) => ({
  attempt_id: 'a-1', attempt_no: 1, phase, terminal, executor_session_id: 'e1',
  command_id: 'c', prompt: 'p', native_session_id: null, started_ms: 1, ended_ms: null,
  last_seq: 0, output: null, output_truncated: false, exit: null, report: null, spawn_count: 1,
});

test('the summary says where the session stands, the detail keeps the transcript', () => {
  const detail = summary('a', {
    attempts: [attempt('RUNNING', false)],
    pending_permissions: [{ id: 'per_1', action: 'edit' }],
  });
  const merged = mergeSession(
    summary('a', {
      status: 'completed', registry_rev: 2, attention: [],
      attempt: { attempt_id: 'a-1', attempt_no: 1, phase: 'COMPLETED', terminal: true, executor_session_id: 'e1' },
    }),
    detail,
  );
  assert.equal(merged.status, 'completed');
  assert.equal(merged.attempts?.[0].prompt, 'p');
  assert.equal(merged.attempts?.[0].terminal, true);
  // Attention is the authority on what still asks.
  assert.deepEqual(merged.pending_permissions, []);
});

test('a detail newer than the summary wins', () => {
  const merged = mergeSession(
    summary('a', { registry_rev: 1, status: 'running' }),
    summary('a', { registry_rev: 2, status: 'completed' }),
  );
  assert.equal(merged.status, 'completed');
});

test('a detail is fetched again only when something it shows has changed', () => {
  const s = summary('a', { last_observed_ms: 1 });
  assert.equal(detailSignature(s), detailSignature({ ...s, last_observed_ms: 2 }));
  assert.notEqual(detailSignature(s), detailSignature({ ...s, status: 'completed' }));
  assert.notEqual(
    detailSignature(s),
    detailSignature({ ...s, attention: [{ id: 'x', kind: 'permission', state: 'OPEN' }] }),
  );
});

const running = { attempt_id: 'a-1', attempt_no: 1, phase: 'RUNNING', terminal: false, executor_session_id: 'e1' };

test('reading a running session does not by itself ask for it again', () => {
  // Every read of a running attempt raises registry_rev on the server, so following it never ends.
  const s = summary('a', { status: 'running', attempt: running, registry_rev: 4, event_cursor: 7 });
  assert.equal(detailSignature(s), detailSignature({ ...s, registry_rev: 5 }));
  assert.notEqual(detailSignature(s), detailSignature({ ...s, event_cursor: 8 }));
  assert.notEqual(detailSignature(s), detailSignature({ ...s, status: 'completed' }));
  // Everything the stream says about a running session that its detail also shows.
  for (const changed of [
    { queue: { position: 2, reason: 'x' } as unknown as ServerSession['queue'] },
    { attempt: { ...running, phase: 'CANCELLING' } },
    { workspace_reservation: { state: 'released' } as unknown as ServerSession['workspace_reservation'] },
    { reservation: 'released' },
    { recovery: 'needs_check' as const },
    { provider: { status: 'exhausted', holds: true } },
    { attention: [{ id: 'att-2', kind: 'permission' as const, state: 'ACKNOWLEDGED' as const }] },
  ]) assert.notEqual(detailSignature(s), detailSignature({ ...s, ...changed }), Object.keys(changed)[0]);
});

test('a session that has ended is read again when its record changes', () => {
  const s = summary('a', { status: 'completed', attempt: { ...running, phase: 'COMPLETED', terminal: true }, registry_rev: 4 });
  assert.notEqual(detailSignature(s), detailSignature({ ...s, registry_rev: 5 }));
});

test('a late answer is dropped, and newer requests do not starve the ones before them', () => {
  const order = answerOrder();
  const first = order.ask('a');
  const second = order.ask('a');
  const third = order.ask('a');
  assert.equal(order.take('a', first), true);
  assert.equal(order.take('a', third), true);
  assert.equal(order.take('a', second), false);
  assert.equal(order.take('b', order.ask('b')), true);
});

test('T02 a session nobody opened shows that it asks, from the summary alone', () => {
  const view = toAgentSession(
    summary('ses-abcdef', {
      status: 'running',
      objective: 'Perbaiki laporan',
      attention: [{ id: 'att-1', kind: 'permission', state: 'OPEN' }],
      attempt: { attempt_id: 'a-1', attempt_no: 1, phase: 'RUNNING', terminal: false, executor_session_id: 'e1' },
      attempt_count: 1,
    }),
    null,
    'owner',
  );
  assert.equal(view.status, 'needs-you');
  assert.equal(view.statusLabel, 'Menunggu izin');
  assert.equal(view.runtime?.latestExecutorSessionId, 'e1');
  assert.equal(view.runtime?.attemptCount, 1);
  assert.equal(view.lastActivitySummary, 'Perbaiki laporan');
});

test('a summary of an ended attempt is not shown as running', () => {
  const view = toAgentSession(
    summary('a', {
      status: 'completed',
      attempt: { attempt_id: 'a-1', attempt_no: 1, phase: 'COMPLETED', terminal: true, executor_session_id: 'e1' },
    }),
    null,
    'owner',
  );
  assert.equal(view.runtime?.running, false);
  assert.equal(view.status, 'idle');
});

test('T08 a server that cannot be reached does not sign a signed-in user out', () => {
  assert.equal(authAfterFailedCheck('authed', 502), 'authed');
  assert.equal(authAfterFailedCheck('authed', null), 'authed');
  assert.equal(authAfterFailedCheck('authed', 401), 'anon');
  assert.equal(authAfterFailedCheck('loading', 401), 'anon');
  assert.equal(authAfterFailedCheck('loading', 502), 'error');
});

test('a revoked account is signed out; other refusals are not', () => {
  assert.equal(authAfterFailedCheck('authed', 403, 'REVOKED'), 'anon');
  assert.equal(authAfterFailedCheck('authed', 403, 'CSRF'), 'authed');
});

test('a detail that answers late never replaces a newer one', () => {
  const done = summary('a', { registry_rev: 5, status: 'completed' });
  const late = summary('a', { registry_rev: 4 });
  assert.equal(keepNewer(done, late), done);
  assert.equal(keepNewer(late, done), done);
  assert.equal(keepNewer(undefined, late), late);
  const attempt = (terminal: boolean) => [{ attempt_id: 'a-1', terminal }] as ServerSession['attempts'];
  const ended = summary('a', { attempts: attempt(true) });
  assert.equal(keepNewer(ended, summary('a', { attempts: attempt(false) })), ended);
});

test('a page asked for before a new snapshot is dropped', () => {
  const state = { ...emptyWorkspace(), link: 'live' as const, next: '900:b' };
  const page = { sessions: [summary('old', { created_ms: 1 })], next: '1:old' };
  assert.equal(applyPage(state, page, '500:z'), state);
  assert.equal(applyPage(state, page, '900:b').next, '1:old');
});

test('the newest executor heartbeat is shown', () => {
  const life = (ms: number) => ({ executor: { last_heartbeat_ms: ms } }) as ServerSession['lifecycle'];
  const merged = mergeSession(summary('a', { lifecycle: life(10) }), summary('a', { lifecycle: life(20) }));
  assert.equal(merged.lifecycle?.executor.last_heartbeat_ms, 20);
});

test('a newer detail keeps the number the list gave the session', () => {
  const summary = { id: 's1', registry_rev: 1, status: 'running', ordinal: 3 } as never;
  const detail = { id: 's1', registry_rev: 2, status: 'running' } as never;
  assert.equal(mergeSession(summary, detail).ordinal, 3);
});

test('an answer without a number does not take away the number already known', () => {
  const had = { id: 's1', registry_rev: 1, ordinal: 7 } as never;
  const got = { id: 's1', registry_rev: 2 } as never;
  assert.equal(keepNewer(had, got).ordinal, 7);
});
