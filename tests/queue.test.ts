import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { ServerQueue, ServerSession } from '../src/lib/api';
import { queueRows, queueText, waitLabel, workLabel } from '../src/lib/queue';
import { isRunning, toAgentSession } from '../src/lib/runtimeSessions';

const queue = (codes: string[], position: number | null = 2): ServerQueue => ({
  entry_id: 'q-a1',
  attempt_id: 'a1',
  state: 'WAITING',
  position,
  priority: 0,
  enqueued_ms: 1,
  decided_ms: null,
  reason: codes[0] ?? null,
  reasons: codes.map((code) => ({ code })),
});

const session = (over: Record<string, unknown>) =>
  ({
    id: 'ses-12345678',
    workspace_name: 'ws',
    status: 'queued',
    title: 't',
    created_ms: 1,
    last_activity_ms: 1,
    event_cursor: 0,
    native_session_id: 'n',
    queue: queue(['WORKSPACE_BUSY', 'EXECUTION_SLOT_EXHAUSTED']),
    attempts: [
      { attempt_id: 'a1', prompt: 'p', phase: 'QUEUED', terminal: false, started_ms: 1, ended_ms: null, output: '', executor_session_id: null, blocks_new_execution: true },
    ],
    ...over,
  }) as unknown as ServerSession;

test('the pill names what the work waits for, as the server said it', () => {
  const labels: Record<string, string> = {
    EXECUTION_SLOT_EXHAUSTED: 'Waiting for execution slot',
    UNRESOLVED_EXECUTION: 'Waiting for execution slot',
    WORKSPACE_BUSY: 'Waiting for workspace',
    WORKSPACE_QUEUED: 'Waiting for workspace',
    WORKSPACE_UNRESOLVED: 'Waiting for workspace',
    DISK_PRESSURE: 'Waiting for resources',
    MEMORY_CAPACITY_INSUFFICIENT: 'Waiting for resources',
    EXECUTOR_UNAVAILABLE: 'Queued',
    SOMETHING_NEW: 'Queued',
  };
  for (const [code, want] of Object.entries(labels)) assert.equal(waitLabel(code), want, code);
  assert.equal(waitLabel(null), 'Queued');
});

test('queued, working and waiting for a human are three different things', () => {
  const queued = toAgentSession(session({}), null, 'u');
  assert.equal(queued.status, 'queued');
  assert.equal(queued.statusLabel, 'Waiting for workspace');
  assert.equal(queued.runtime?.running, false);
  assert.equal(queued.runtime?.canFollowUp, false);
  assert.equal(queued.runtime?.queue?.canCancel, true);
  assert.match(queued.workingLabel!, /posisi 2.*Workspace ini sedang ditulis.*sesi lain\./);

  const running = { status: 'running', queue: { ...queue([]), state: 'DISPATCHED', position: null } };
  const attempt = [{ attempt_id: 'a1', prompt: 'p', phase: 'RUNNING', terminal: false, started_ms: 1 }];
  const live = toAgentSession(session({ ...running, attempts: attempt }), null, 'u');
  assert.deepEqual([live.status, live.statusLabel, live.runtime?.queue], ['live', 'Running', null]);

  const asks = { ...running, attempts: attempt, pending_permissions: [{ id: 'p1', action: 'edit' }] };
  const human = toAgentSession(session(asks), null, 'u');
  assert.deepEqual([human.status, human.statusLabel], ['needs-you', 'Needs attention']);
});

test('the other states keep their own names', () => {
  const l = (runtime_state: string) => ({ lifecycle: { runtime_state } });
  assert.equal(workLabel(session({ status: 'starting' })), 'Starting');
  assert.equal(workLabel(session({ status: 'running', ...l('verifying_stop') })), 'Stopping');
  assert.equal(workLabel(session({ status: 'unknown' })), 'Unknown');
  assert.equal(workLabel(session({ status: 'cancel_unverified' })), 'Unknown');
  assert.equal(workLabel(session({ status: 'completed' })), 'completed');
});

test('from the list alone, without attempts, waiting work is not taken for running work', () => {
  const s = session({ attempts: undefined });
  assert.equal(isRunning(s), false);
  assert.equal(toAgentSession(s, null, 'u').status, 'queued');
});

test('work cancelled in the queue is not said to have been stopped', () => {
  const s = session({
    status: 'cancelled',
    queue: { ...queue([]), state: 'CANCELLED', position: null },
    attempts: [{ attempt_id: 'a1', prompt: 'p', phase: 'CANCELLED', terminal: true, started_ms: 1, ended_ms: 2, output: '', executor_session_id: null }],
  });
  const shown = toAgentSession(s, null, 'u');
  assert.equal((shown.timeline[0] as { deliveryStatus?: string }).deliveryStatus, undefined);
  const said = shown.timeline[1] as { text: string };
  assert.match(said.text, /tidak ada proses yang pernah dijalankan/);
  assert.deepEqual(shown.runtime?.resources[0], ['Antrean', 'dibatalkan']);
});

test('a position that is not known is not invented, and the workspace row names its token', () => {
  assert.equal(queueText(queue([], null)), 'Mengantre. Berjalan sendiri saat gilirannya.');
  const w = { attempt_id: 'a1', state: 'held', generation: 7, acquired_ms: 1, released_ms: null };
  assert.deepEqual(queueRows(null, w), [['Hak tulis workspace', 'dipegang sesi ini (#7)']]);
  assert.deepEqual(queueRows(undefined, undefined), []);
});

test('an instruction that waits is not shown as delivered', () => {
  const s = session({
    attempts: [{ attempt_id: 'a1', prompt: 'p', phase: 'QUEUED', terminal: false, started_ms: 1, ended_ms: 0, output: '', executor_session_id: null }],
  });
  const first = toAgentSession(s, null, 'u').timeline[0] as { deliveryStatus?: string };
  assert.equal(first.deliveryStatus, 'queued');
});
