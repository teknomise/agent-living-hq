import test from 'node:test';
import assert from 'node:assert/strict';
import { ARCHIVE_AFTER_MS, officeCharacters, type Character } from '../src/lib/officeActivity';
import type { ServerSession } from '../src/lib/api';

const NOW = 10_000_000;

function session(id: string, over: Partial<ServerSession> = {}): ServerSession {
  return {
    id, workspace_id: 'w1', workspace_name: 'ws', runtime: 'opencode', native_session_id: 'n',
    model: null, status: 'running', title: id, created_ms: 1000, last_activity_ms: NOW,
    event_cursor: 0, attention: [], freshness: 'fresh',
    attempt: { attempt_id: `a-${id}`, attempt_no: 1, phase: 'RUNNING', terminal: false, executor_session_id: 'e' },
    lifecycle: life('running'),
    ...over,
  };
}

function life(runtime_state: string, executor = 'responsive') {
  return { runtime_state, executor: { state: executor }, actions: {}, termination: {}, containment: {}, failure: null } as never;
}

const call = (kind: string, ended_ms: number | null = null) => ({ kind, since_ms: 1, ended_ms });
const one = (over: Partial<ServerSession>, link: 'live' | 'stale' = 'live'): Character =>
  officeCharacters([session('ses-0001', over)], link, NOW)[0];

test('T01 T02 T03 every native session is one character, also in one workspace', () => {
  const all = officeCharacters([session('ses-aaaa1111'), session('ses-bbbb2222')], 'live', NOW);
  assert.equal(all.length, 2);
  assert.notEqual(all[0].tag, all[1].tag);
  assert.notEqual(all[0].name, all[1].name);
});

test('T04 T05 identity comes from the session id, not from order, attempt or repetition', () => {
  const a = session('ses-aaaa1111');
  const b = session('ses-bbbb2222', { created_ms: 2000 });
  const first = officeCharacters([a, b], 'live', NOW);
  const again = officeCharacters(
    [b, { ...a, attempt_count: 2, attempt: { ...a.attempt!, attempt_id: 'a2', attempt_no: 2 } }, a],
    'live',
    NOW,
  );
  assert.equal(again.length, 2);
  assert.deepEqual(again.map((c) => [c.sessionId, c.tag, c.name]), first.map((c) => [c.sessionId, c.tag, c.name]));
});

test('T06 the work status follows the state of the server', () => {
  const starting = one({ status: 'starting', lifecycle: life('starting') });
  assert.deepEqual([starting.activity, starting.room], ['starting', 'development']);
  const working = one({});
  assert.deepEqual([working.activity, working.label, working.room, working.motion], ['working', 'Bekerja', 'development', 'work']);
  const stopping = one({ lifecycle: life('stopping') });
  assert.equal(stopping.activity, 'stopping');
});

test('T07 a tool is named only on evidence of the runtime', () => {
  for (const [kind, room] of [
    ['reading', 'research'], ['writing', 'development'], ['command', 'development'],
    ['test', 'operations'], ['working', 'development'],
  ] as const) {
    const c = one({ activity: call(kind) });
    assert.deepEqual([c.activity, c.room], [kind, room]);
  }
  assert.equal(one({ activity: null }).activity, 'working');
  assert.equal(one({ activity: call('dancing') }).activity, 'working');
  assert.match(one({ activity: call('reading', 5) }).label, /^Baru saja/);
  assert.doesNotMatch(one({ activity: call('reading') }).label, /^Baru saja/);
});

test('T08 queued and blocked work waits in the waiting area', () => {
  const queue = (reason: string) => ({ state: 'WAITING', reason, reasons: [{ code: reason }] }) as never;
  for (const [reason, activity] of [
    ['EXECUTION_SLOT_EXHAUSTED', 'queued'],
    ['MEMORY_PRESSURE', 'resource_blocked'],
    ['PROVIDER_QUOTA_EXHAUSTED', 'quota_blocked'],
  ] as const) {
    const c = one({ status: 'queued', queue: queue(reason), lifecycle: life('queued') });
    assert.deepEqual([c.activity, c.room, c.motion], [activity, 'waiting', 'idle']);
  }
});

test('T09 disconnected and unknown are apart from the queue and do not move', () => {
  const unknown = one({ status: 'unknown', lifecycle: life('unverified') });
  assert.deepEqual([unknown.activity, unknown.room, unknown.motion], ['unknown', 'command', 'none']);
  const gone = one({ lifecycle: life('running', 'disconnected'), activity: call('writing') });
  assert.deepEqual([gone.activity, gone.room, gone.motion], ['disconnected', 'command', 'none']);
  assert.equal(one({ status: 'cancel_unverified' }).room, 'command');
});

test('T10 T11 attention is on the session that asks, and only while it asks', () => {
  const asking = session('ses-aaaa1111', {
    lifecycle: life('waiting_permission'),
    attention: [{ id: 'att-1', kind: 'permission', state: 'OPEN' }],
    activity: call('writing'),
  });
  const [a, b] = officeCharacters([asking, session('ses-bbbb2222', { created_ms: 2000 })], 'live', NOW);
  assert.deepEqual(a.attention, { id: 'att-1', kind: 'permission', unverified: false });
  assert.deepEqual([a.activity, a.room, a.motion], ['waiting_permission', 'development', 'idle']);
  assert.equal(b.attention, null);
  assert.equal(one({ attention: [] }).attention, null);
  const queued = one({ status: 'queued', queue: { state: 'WAITING', reason: null, reasons: [] } as never });
  assert.equal(queued.attention, null);
});

test('T15 history is not drawn as active; an end rests for a while', () => {
  const ended = (status: string, ago: number) =>
    session(`ses-${status}-${ago}`, {
      status,
      last_activity_ms: NOW - ago,
      attempt: { attempt_id: 'a', attempt_no: 1, phase: status.toUpperCase(), terminal: true, executor_session_id: 'e' },
      lifecycle: life('ended'),
    });
  const all = officeCharacters(
    [ended('completed', 1000), ended('failed', 1000), ended('completed', ARCHIVE_AFTER_MS + 1)],
    'live',
    NOW,
  );
  assert.equal(all.length, 2);
  assert.deepEqual(all.map((c) => [c.activity, c.room, c.motion]), [
    ['completed', 'pantry', 'none'],
    ['failed', 'pantry', 'none'],
  ]);
  const old = session('ses-old', {
    status: 'failed',
    last_activity_ms: 0,
    attention: [{ id: 'att-9', kind: 'failure', state: 'OPEN' }],
    attempt: { attempt_id: 'a', attempt_no: 1, phase: 'FAILED', terminal: true, executor_session_id: 'e' },
    lifecycle: life('ended'),
  });
  assert.equal(officeCharacters([old], 'live', NOW)[0].room, 'command');
});

test('T16 T18 old data is not shown as live and nothing works without a live stream', () => {
  const c = one({ activity: call('writing') }, 'stale');
  assert.equal(c.connection, 'stale');
  assert.equal(c.motion, 'none');
  assert.equal(c.room, 'development');
  assert.match(c.label, /^Data lama/);
});

test('a runtime that is still coming up is starting, not working', () => {
  for (const state of ['initializing', 'starting']) {
    assert.equal(one({ lifecycle: life(state) }).activity, 'starting', state);
  }
});

test('an Executor that has not answered claims no work', () => {
  const c = one({ lifecycle: life('running', 'unknown'), activity: call('writing') });
  assert.deepEqual([c.activity, c.motion], ['unknown', 'none']);
});

test('the pose shows only what is known', () => {
  for (const [kind, pose] of [['writing', 'type'], ['command', 'type'], ['reading', 'read'], ['test', 'watch'], ['working', 'sit']] as const) {
    assert.equal(one({ activity: call(kind) }).pose, pose, kind);
  }
  // No tool, no typing.
  assert.equal(one({ activity: null }).pose, 'sit');
  assert.equal(one({ lifecycle: life('waiting_permission'), attention: [{ id: 'a', kind: 'permission', state: 'OPEN' }] }).pose, 'raise');
  assert.equal(one({ status: 'queued', lifecycle: life('queued') }).pose, 'wait');
  assert.equal(one({ status: 'completed', lifecycle: life('ended') }).pose, 'rest');
  assert.equal(one({ status: 'unknown' }).pose, 'trouble');
  assert.equal(one({ status: 'failed', lifecycle: life('ended') }).pose, 'trouble');
});

test('the status of the process is told in Indonesian, apart from what it does', () => {
  assert.equal(one({ activity: call('writing') }).status, 'Berjalan');
  assert.equal(one({ status: 'completed', lifecycle: life('ended') }).status, 'Selesai');
  assert.equal(one({ status: 'unknown' }).status, 'Belum pasti');
});

test('the name is that of the numbered session', () => {
  assert.equal(officeCharacters([session('ses-0001', { ordinal: 3 })], 'live', NOW)[0].name, 'OpenCode 03');
});
