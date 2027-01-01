// E05.07: what the control dock says and offers, for every state of a session.
import { test } from 'node:test';
import assert from 'node:assert/strict';

import type { ServerAttempt, ServerLifecycle, ServerSession } from '../src/lib/api';
import { parseOpenCodeOutput } from '../src/lib/opencodeEvents';
import { initialLiveState } from '../src/lib/liveStream';
import { asStale, toAgentSession } from '../src/lib/runtimeSessions';
import { controlState, commandUnderWay } from '../src/lib/controls';
import { ApiError } from '../src/lib/api';
import { RequestIds, answerLost, outcomeUnknown, provenNothingRan } from '../src/lib/requestIds';
import { forgetSend, loadSends, rememberSend } from '../src/lib/conversation';

const QUOTA = 'Free usage limit reached. Connect a provider or switch models.';
const line = (type: string, data: Record<string, unknown> = {}) => JSON.stringify({ type, data: { sessionID: 's', ...data } }) + '\n';
const tool = (id: string, command: string) =>
  line('session.tool.input.started', { id, name: 'bash' }) + line('session.tool.called', { id, input: { command } });
const quota =
  line('session.step.failed', { error: { type: 'provider.free-limit', message: QUOTA } }) +
  line('session.execution.failed', { error: { type: 'provider.free-limit', message: QUOTA } });

function attempt(over: Partial<ServerAttempt> = {}): ServerAttempt {
  return {
    attempt_id: 'a1', attempt_no: 1, executor_session_id: 'x1', command_id: 'c1', prompt: 'Jalankan uji.', phase: 'COMPLETED', terminal: true,
    native_session_id: 's', started_ms: 1_000_000, ended_ms: 1_030_000, last_seq: 1, output: '', output_truncated: false, exit: null, report: null,
    spawn_count: 1, ...over,
  };
}
function session(over: Partial<ServerSession> = {}, attempts: ServerAttempt[] = [attempt()]): ServerSession {
  return {
    id: 'ses-abcd1234', workspace_id: 'w1', workspace_name: 'e03-ws', runtime: 'opencode', native_session_id: 's', model: null, status: 'completed',
    title: 'Jalankan uji.', created_ms: 1, last_activity_ms: 2, event_cursor: 0, attempts, ...over,
  };
}
const running = (output: string, over: Partial<ServerSession> = {}) => {
  const a = attempt({ phase: 'RUNNING', terminal: false, ended_ms: null, output: null });
  const live = { ...initialLiveState('x1'), hasSnapshot: true, text: output };
  return toAgentSession(session({ status: 'running', ...over }, [a]), live, 'owner');
};
const agentOf = (s: ReturnType<typeof toAgentSession>) => {
  const found = [...s.timeline].reverse().find((i) => i.kind === 'agent_message');
  assert.ok(found && found.kind === 'agent_message');
  return found;
};


const life = (runtime_state: string, stop: string | null = null, executor = 'responsive'): ServerLifecycle => ({
  runtime_state, runtime_liveness: 'alive', freshness: 'fresh', survivors: null,
  executor: { state: executor, last_heartbeat_ms: 1 },
  termination: { state: 'not_requested', forced: null, ended_by: null },
  containment: { level: 'DEGRADED' }, failure: null,
  actions: {
    stop: { available: stop === null, reason: stop },
    cancel_queue: { available: false, reason: 'NOT_QUEUED' },
    send_message: { available: false, reason: 'NOT_ENDED' },
    answer_permission: { available: true, reason: null },
  },
} as unknown as ServerLifecycle);
const open = (phase: string, status: string, over: Partial<ServerSession> = {}) =>
  controlState(session({ status, lifecycle: life('running'), ...over }, [attempt({ phase, terminal: false, ended_ms: null })]));

test('running: stop is offered, for the attempt that is shown', () => {
  const c = open('RUNNING', 'running');
  assert.equal(c.kind, 'running');
  assert.equal(c.stop?.label, 'Hentikan');
  assert.equal(c.stop?.disabled, null);
  assert.equal(c.attemptId, 'a1');
  assert.equal(c.connection, 'Tersambung');
  assert.equal(c.data, 'Terkini');
  assert.equal(c.attention, 'Tidak ada');
});

test('nothing that does not exist is offered', () => {
  const words = JSON.stringify([open('RUNNING', 'running'), controlState(session())]);
  assert.doesNotMatch(words, /Pause|Jeda|Resume|Restart|Paksa/i);
});

test('queued: only the queue can be left; blocked by a resource says so', () => {
  const q = controlState(session({ status: 'queued' }, [attempt({ phase: 'QUEUED', terminal: false, executor_session_id: null, ended_ms: null })]));
  assert.equal(q.kind, 'queued');
  assert.equal(q.stop, null);
  assert.equal(q.cancelQueue?.disabled, null);
  const b = controlState(session({ status: 'queued', attention: [{ id: 'x', kind: 'resource', state: 'OPEN' }] }, [attempt({ phase: 'QUEUED', terminal: false, executor_session_id: null, ended_ms: null })]));
  assert.equal(b.kind, 'blocked');
});

test('waiting for permission is attention, not a connection or an execution problem', () => {
  const c = open('RUNNING', 'running', { pending_permissions: [{ id: 'p', action: 'shell' }] });
  assert.equal(c.kind, 'permission');
  assert.equal(c.attention, 'Menunggu izin Anda');
  assert.equal(c.connection, 'Tersambung');
});

test('starting and stopping say why stop cannot be pressed', () => {
  const s = controlState(session({ status: 'starting', lifecycle: life('initializing', 'NOT_STARTED') }, [attempt({ phase: 'REQUESTED', terminal: false, ended_ms: null })]));
  assert.equal(s.kind, 'starting');
  assert.match(s.stop!.disabled!, /belum dimulai/);
  const t = open('RUNNING', 'running', { lifecycle: life('stopping', 'STOP_IN_PROGRESS') });
  assert.equal(t.kind, 'stopping');
  assert.match(t.stop!.disabled!, /sedang berjalan/);
});

test('a stop that was sent and is not finished survives a reload', () => {
  const c = open('RUNNING', 'running', { command: { type: 'session.stop', state: 'DISPATCHED', attempt_id: 'a1', target: null } });
  assert.equal(c.kind, 'stopping');
  assert.ok(c.stop!.disabled);
});

test('a decision that is on its way cannot be given again', () => {
  const c = open('RUNNING', 'running', {
    pending_permissions: [{ id: 'p', action: 'shell' }],
    command: { type: 'session.permission', state: 'DISPATCHED', attempt_id: 'a1', target: 'p' },
  });
  assert.equal(c.deciding, 'p');
});

test('an unverified stop can be repeated and checked', () => {
  const c = open('CANCEL_UNVERIFIED', 'cancel_unverified', { lifecycle: life('unverified') });
  assert.equal(c.kind, 'stop_unverified');
  assert.equal(c.stop?.label, 'Ulangi penghentian');
  assert.equal(c.stop?.disabled, null);
  assert.equal(c.check, 'runtime');
  assert.match(c.execution, /belum/i);
});

test('a lost executor does not mean the process stopped', () => {
  const c = open('RUNNING', 'running', { lifecycle: life('running', 'EXECUTOR_DISCONNECTED', 'disconnected') });
  assert.equal(c.kind, 'disconnected');
  assert.equal(c.connection, 'Executor terputus');
  assert.match(c.execution, /mungkin masih berjalan/);
  assert.match(c.stop!.disabled!, /Executor/);
  assert.equal(c.check, 'runtime');
});

test('an unknown outcome is not called stopped or done', () => {
  const c = open('UNKNOWN', 'unknown', { lifecycle: life('unverified') });
  assert.equal(c.kind, 'unknown');
  assert.equal(c.check, 'runtime');
  assert.doesNotMatch(c.execution, /selesai|berhenti/i);
});

test('ended states offer no stop', () => {
  for (const [status, phase, kind] of [['completed', 'COMPLETED', 'completed'], ['failed', 'FAILED', 'failed'], ['cancelled', 'CANCELLED', 'cancelled']]) {
    const c = controlState(session({ status }, [attempt({ phase })]));
    assert.equal(c.kind, kind);
    assert.equal(c.stop, null);
    assert.equal(c.cancelQueue, null);
  }
});

test('quota is named when the server says the failure is one', () => {
  const c = controlState(session({ status: 'failed', attention: [{ id: 'x', kind: 'quota', state: 'OPEN' }] }, [attempt({ phase: 'FAILED' })]));
  assert.equal(c.kind, 'quota');
  assert.equal(c.execution, 'Kuota habis');
});

test('old data: nothing is claimed as current, stopping stays possible, approving does not', () => {
  const s = asStale(running('', { lifecycle: life('running') }));
  const c = s.runtime!.control;
  assert.equal(c.data, 'Lama');
  assert.equal(c.connection, 'Browser terputus');
  assert.match(c.execution, /terakhir diketahui/);
  assert.equal(c.stop?.disabled, null);
  assert.match(c.approveBlock!, /Data lama/);
});

const asked = (tool: string) => line('permission.asked', { id: 'per1', action: 'shell', source: { type: 'tool', id: tool } });
const refused = tool('t1', 'rm x') + asked('t1') + line('permission.replied', { requestID: 'per1', reply: 'reject' })
  + line('session.tool.failed', { id: 't1', error: { message: 'The user declined this tool call', type: 'aborted' } })
  + line('session.step.failed', { error: { message: 'Step interrupted', type: 'aborted' } })
  + line('session.execution.interrupted', { reason: 'user' });

test('a refused permission is called refused, not a failure of the tool', () => {
  const run = parseOpenCodeOutput(refused);
  assert.equal(run.denied, true);
  assert.equal(run.activities[0].status, 'denied');
  assert.deepEqual(run.errors, []);
  const s = toAgentSession(session({ status: 'failed' }, [attempt({ phase: 'FAILED', output: refused })]), null, 'owner');
  const notices = agentOf(s).notices!;
  assert.equal(notices.length, 1);
  assert.match(notices[0].title, /^Izin ditolak/);
});

test('without a refusal by the user nothing is called refused', () => {
  const out = tool('t1', 'rm x') + asked('t1') + line('permission.replied', { requestID: 'per1', reply: 'once' })
    + line('session.tool.failed', { id: 't1', error: { message: 'exit 2' } }) + line('session.step.failed', { error: { message: 'Step interrupted' } });
  const run = parseOpenCodeOutput(out);
  assert.equal(run.denied, false);
  assert.equal(run.activities[0].status, 'failed');
  assert.equal(run.activities[0].output, 'exit 2');
  assert.deepEqual(run.errors, ['Step interrupted']);
});

test('the refused tool is the one that asked, also when another is open', () => {
  const out = tool('t0', 'sleep 1') + tool('t1', 'rm x') + asked('t1') + line('permission.replied', { requestID: 'per1', reply: 'reject' });
  assert.deepEqual(parseOpenCodeOutput(out).activities.map((a) => a.status), ['running', 'denied']);
});

test('a limit of the provider is known by the type of the error, whatever its words are', () => {
  const out = line('session.step.failed', { error: { type: 'provider.free-limit', message: 'synthetic' } });
  assert.equal(parseOpenCodeOutput(out).limited, true);
  assert.equal(parseOpenCodeOutput(line('session.step.failed', { error: { type: 'provider.auth', message: 'no' } })).limited, false);
  const s = toAgentSession(session({ status: 'failed' }, [attempt({ phase: 'FAILED', output: out })]), null, 'owner');
  assert.equal(s.runtime!.control.kind, 'quota');
  assert.equal(s.runtime!.control.execution, 'Kuota habis');
  assert.match(agentOf(s).notices![0].title, /^Kuota model habis/);
});

test('an instruction held back by the provider is blocked, not merely queued', () => {
  const c = controlState(session({ status: 'queued', attention: [{ id: 'x', kind: 'quota', state: 'OPEN' }] }, [attempt({ phase: 'QUEUED', terminal: false, executor_session_id: null, ended_ms: null })]));
  assert.equal(c.kind, 'blocked');
  assert.equal(c.stop, null);
});

test('a lost connection is a lost answer; a refusal is an answer', () => {
  for (const status of [0, 408, 500, 504]) assert.equal(answerLost(new ApiError(status, 'x', 'x')), true, String(status));
  assert.equal(answerLost(new TypeError('body cut off')), true);
  for (const status of [400, 401, 409]) assert.equal(answerLost(new ApiError(status, 'x', 'x')), false, String(status));
});

test('after a refusal nothing is called stopped before the attempt has ended', () => {
  const out = tool('t1', 'rm x') + line('permission.replied', { requestID: 'p', reply: 'reject' });
  const unsure = toAgentSession(session({ status: 'unknown' }, [attempt({ phase: 'UNKNOWN', terminal: false, ended_ms: null, output: out })]), { ...initialLiveState('x1'), hasSnapshot: true, text: out }, 'owner');
  const stopped = toAgentSession(session({ status: 'cancel_unverified' }, [attempt({ phase: 'CANCEL_UNVERIFIED', terminal: false, ended_ms: null, output: out })]), null, 'owner');
  for (const s of [unsure, stopped]) {
    const words = agentOf(s).notices!.map((n) => n.title).join(' | ');
    assert.doesNotMatch(words, /instruksi ini berhenti/);
    assert.match(words, /Izin ditolak/);
    assert.match(words, /belum/);
  }
});

test('an instruction keeps the attempt it was written after, also when it is sent again', async () => {
  const kept: Record<string, string> = {};
  const store = { load: () => ({ ...kept }), save: (open: Record<string, string>) => { for (const k of Object.keys(kept)) delete kept[k]; Object.assign(kept, open); } };
  const ids = new RequestIds(() => 'id-000000001', store);
  const lost = () => Promise.reject(new ApiError(0, 'NETWORK_ERROR', 'x'));
  await assert.rejects(ids.run(['message', 's', 'go'], lost, false, 'a1'));
  assert.deepEqual(ids.unanswered(), [{ id: 'id-000000001', parts: ['message', 's', 'go'], after: 'a1' }]);
  const seen: (string | null)[][] = [];
  await ids.run(['message', 's', 'go'], async (id, after) => { seen.push([id, after]); }, false, 'a3');
  assert.deepEqual(seen, [['id-000000001', 'a1']]);
  assert.deepEqual(ids.unanswered(), []);
});

test('what this tab sent and has no answer for is kept with the tab', () => {
  const kept = new Map<string, string>();
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) };
  rememberSend(store, { id: 'i1', sessionId: 's', prompt: 'go' });
  rememberSend(store, { id: 'i2', sessionId: 's', prompt: 'again' });
  assert.equal(loadSends(store).length, 2);
  forgetSend(store, 'i1');
  assert.deepEqual(loadSends(store).map((s) => s.id), ['i2']);
  forgetSend(store, 'i2');
  assert.equal(kept.size, 0);
});

test('a server error that says what happened is not called an unknown outcome', () => {
  assert.equal(outcomeUnknown(new ApiError(502, 'EXECUTOR_UNREACHABLE', 'x')), false);
  assert.equal(outcomeUnknown(new ApiError(502, 'SOMETHING_NEW', 'x')), true);
  assert.equal(outcomeUnknown(new ApiError(0, 'NETWORK_ERROR', 'x')), true);
});

test('forgetting a request forgets it in the page too, also when another tab cleared the list', async () => {
  const kept: Record<string, string> = {};
  const store = { load: () => ({ ...kept }), save: (open: Record<string, string>) => { for (const k of Object.keys(kept)) delete kept[k]; Object.assign(kept, open); } };
  let n = 0;
  const ids = new RequestIds(() => `id-00000000${++n}`, store);
  await assert.rejects(ids.run(['message', 's', 'go'], () => Promise.reject(new ApiError(0, 'NETWORK_ERROR', 'x'))));
  for (const k of Object.keys(kept)) delete kept[k]; // the other tab
  ids.forget('id-000000001');
  let used = '';
  await ids.run(['message', 's', 'go'], async (id) => void (used = id));
  assert.equal(used, 'id-000000002');
});

test('an id the tab kept is used again for the same words, after a reload as well', async () => {
  const ids = new RequestIds(() => 'id-new00001');
  ids.adopt(['message', 's', 'go'], 'id-kept0001', 'a1');
  const seen: (string | null)[] = [];
  await ids.run(['message', 's', 'go'], async (id, after) => void seen.push(id, after), false, 'a2');
  assert.deepEqual(seen, ['id-kept0001', 'a1']);
});

test('stop waits while the conversation is behind the latest instruction', () => {
  const c = controlState(session(
    { status: 'running', lifecycle: life('running'), attempt: { attempt_id: 'a2', attempt_no: 2, phase: 'RUNNING', terminal: false, executor_session_id: 'x2' } },
    [attempt()],
  ));
  assert.equal(c.kind, 'running');
  assert.match(c.stop!.disabled!, /sedang dimuat/);
});

test('a stop that was not proven is repeated as a new command', () => {
  const c = open('RUNNING', 'running', { command: { type: 'session.stop', state: 'UNCERTAIN', attempt_id: 'a1', target: null } });
  assert.equal(c.again, true);
  assert.equal(open('RUNNING', 'running').again, false);
});

test('why a new instruction is blocked is said once, at the composer', () => {
  const s = toAgentSession(session({ status: 'cancel_unverified' }, [attempt({ phase: 'CANCEL_UNVERIFIED', terminal: false, ended_ms: null })]), null, 'owner');
  assert.doesNotMatch(agentOf(s).notices![0].title, /diblokir/);
  assert.match(s.runtime!.sendBlock!, /diblokir/);
  assert.equal(s.runtime!.control.note, null);
});

test('a code that says nothing ran is told apart from an unknown outcome', () => {
  assert.equal(provenNothingRan(new ApiError(502, 'NOT_SPAWNED', 'x')), true);
  assert.equal(provenNothingRan(new ApiError(502, 'UPSTREAM', 'x')), false);
  assert.equal(provenNothingRan(new ApiError(0, 'NETWORK_ERROR', 'x')), false);
});

test('old data: the queue cannot be left, since the instruction may run by now', () => {
  const s = asStale(running('', { status: 'queued', lifecycle: life('queued') }));
  assert.equal(s.runtime!.control.kind, 'queued');
  assert.match(s.runtime!.control.cancelQueue!.disabled!, /mungkin sudah berjalan/);
});

test('a stop or a decision without a result is looked at again; a queued instruction is not', () => {
  const with_ = (type: string, state: string) => ({ command: { type, state, attempt_id: 'a', target: null } }) as never;
  assert.deepEqual(['ACCEPTED', 'DISPATCHED', 'ACKNOWLEDGED', 'COMPLETED', 'REJECTED', 'UNCERTAIN'].map((s) => commandUnderWay(with_('session.stop', s))), [true, true, true, false, false, false]);
  assert.equal(commandUnderWay(with_('session.permission', 'DISPATCHED')), true);
  assert.equal(commandUnderWay(with_('session.send', 'ACCEPTED')), false);
  assert.equal(commandUnderWay(with_('session.create', 'ACCEPTED')), false);
  assert.equal(commandUnderWay(undefined), false);
});
