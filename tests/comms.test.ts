// E05 batch 3.1: what the Communication workspace says about a session.
import { test } from 'node:test';
import assert from 'node:assert/strict';

import type { ServerAttempt, ServerSession } from '../src/lib/api';
import { parseOpenCodeOutput } from '../src/lib/opencodeEvents';
import { initialLiveState, reduceLive } from '../src/lib/liveStream';
import { asStale, toAgentSession } from '../src/lib/runtimeSessions';
import { matchesSession, sessionGroup } from '../src/lib/commsList';
import { atBottom, dropSentDraft, loadDrafts, saveDrafts, sendsOnEnter } from '../src/lib/conversation';
import { forgetView } from '../src/lib/forgetAccount';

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

test('one failure reported by two events is said once', () => {
  assert.deepEqual(parseOpenCodeOutput(quota).errors, [QUOTA]);
  const s = toAgentSession(session({ status: 'failed' }, [attempt({ phase: 'FAILED', output: quota })]), null, 'owner');
  const reply = agentOf(s);
  assert.equal(reply.notices?.length, 1);
  assert.match(reply.notices![0].title, /Kuota model habis/);
  assert.deepEqual(reply.notices![0].details, [QUOTA]);
  assert.equal(JSON.stringify(reply).split('Free usage limit reached').length - 1, 1);
});

test('a tool that failed is not reported as done', () => {
  const out = tool('t1', 'npm run lint') + line('session.tool.failed', { id: 't1', message: 'exit 2' });
  const run = parseOpenCodeOutput(out);
  assert.equal(run.activities[0].status, 'failed');
  assert.equal(run.activities[0].output, 'exit 2');
});

test('a tool without a result is not "in progress" once the attempt ended', () => {
  for (const phase of ['COMPLETED', 'FAILED', 'CANCELLED', 'CANCEL_UNVERIFIED']) {
    const s = toAgentSession(session({ status: 'cancelled' }, [attempt({ phase, output: tool('t1', 'sleep 9') })]), null, 'owner');
    assert.equal(agentOf(s).activities![0].status, 'interrupted', phase);
    assert.equal(agentOf(s).streaming, false, phase);
  }
});

test('a tool waits for permission, not "running" and not done', () => {
  const s = running(tool('t1', 'rm x'), { pending_permissions: [{ id: 'p', action: 'bash' }] });
  assert.equal(agentOf(s).activities![0].status, 'waiting');
  assert.match(s.runtime!.sendBlock!, /keputusan izin/);
});

test('an unknown state is never called running', () => {
  const a = attempt({ phase: 'UNKNOWN', terminal: false, ended_ms: null, output: tool('t1', 'npm run build') });
  const s = toAgentSession(session({ status: 'unknown' }, [a]), { ...initialLiveState('x1'), hasSnapshot: true, text: a.output! }, 'owner');
  assert.equal(agentOf(s).activities![0].status, 'unknown');
  assert.equal(agentOf(s).streaming, false);
  assert.match(s.runtime!.sendBlock!, /belum pasti/);
  assert.doesNotMatch(s.runtime!.sendBlock!, /berjalan —|sedang berjalan/);
  assert.doesNotMatch(s.workingLabel ?? '', /sedang mengeksekusi/);
});

test('a running attempt streams; the reason to wait says so', () => {
  const s = running(tool('t1', 'npm test'));
  assert.equal(agentOf(s).activities![0].status, 'running');
  assert.equal(agentOf(s).streaming, true);
  assert.match(s.runtime!.sendBlock!, /Eksekusi sedang berjalan/);
});

test('a finished session with a native id can be written to', () => {
  const s = toAgentSession(session(), null, 'owner');
  assert.equal(s.runtime!.sendBlock, null);
});

test('each instruction is a turn with its number and its end', () => {
  const s = toAgentSession(session({}, [attempt(), attempt({ attempt_id: 'a2', attempt_no: 2, prompt: 'Lanjutkan.', output: line('session.text.delta', { delta: 'ok' }) })]), null, 'owner');
  const asked = s.timeline.filter((i) => i.kind === 'user_message');
  assert.deepEqual(asked.map((i) => i.kind === 'user_message' && i.turn), [1, 2]);
  assert.equal(agentOf(s).text, 'ok');
});

test('a session that is not opened shows its latest instruction', () => {
  const summary = session({ attempts: undefined, objective: 'Tugas pertama', attempt: { attempt_id: 'a3', attempt_no: 3, phase: 'COMPLETED', terminal: true, executor_session_id: 'x', prompt: 'Instruksi terbaru\ndua baris' } });
  delete summary.attempts;
  assert.equal(toAgentSession(summary, null, 'owner').lastActivitySummary, 'Anda: Instruksi terbaru dua baris');
});

const frame = (seq: number, text: string) => ({ kind: 'snapshot', cursor: { stream_seq: seq }, phase: 'RUNNING', output_tail: text });
const delta = (text: string) => line('session.text.delta', { assistantMessageID: 'm', ordinal: 0, delta: text });

test('a reconnection keeps what was already received, without doubling it', () => {
  let s = reduceLive(initialLiveState('x1'), frame(2, delta('satu ') + delta('dua ')));
  // The server only returns the end of what it has.
  s = reduceLive(s, frame(3, delta('dua ') + delta('tiga')));
  assert.equal(parseOpenCodeOutput(s.text).texts.join(''), 'satu dua tiga');
});

test('a reconnection with a hole says so instead of gluing the ends', () => {
  let s = reduceLive(initialLiveState('x1'), frame(2, delta('satu ')));
  s = reduceLive(s, frame(9, delta('sembilan')));
  assert.equal(s.missing, true);
  assert.equal(parseOpenCodeOutput(s.text).texts.join(''), 'satu sembilan');
});

test('text the server held back arrives ahead of the event it came with', () => {
  let s = reduceLive(initialLiveState('x1'), frame(1, delta('satu ')));
  const event = { stream_seq: 2, event_type: 'opencode.event', payload: { event: JSON.parse(delta('tiga')) } };
  s = reduceLive(s, { kind: 'event', event, before: delta('dua ') });
  assert.equal(parseOpenCodeOutput(s.text).texts.join(''), 'satu dua tiga');
  // The same event again adds nothing, what came with it neither.
  s = reduceLive(s, { kind: 'event', event, before: delta('dua ') });
  assert.equal(parseOpenCodeOutput(s.text).texts.join(''), 'satu dua tiga');
});

test('a cut first line of a long tail is not shown as text', () => {
  const whole = delta('awal ') + delta('x'.repeat(17_000)) + delta(' akhir');
  const tail = whole.slice(-16384);
  const s = reduceLive(initialLiveState('x1'), frame(5, tail));
  assert.equal(s.missing, true);
  assert.deepEqual(parseOpenCodeOutput(s.text).rawLines, []);
});

test('a snapshot the server says is only the end says so, however short it is', () => {
  const s = reduceLive(initialLiveState('x1'), { ...frame(5, delta('akhir')), output_cut: true });
  assert.equal(s.missing, true);
  const again = reduceLive(initialLiveState('x1'), { kind: 'resync_required', cursor: { stream_seq: 5 }, snapshot: { phase: 'RUNNING', output_tail: delta('akhir'), output_cut: true } });
  assert.equal(again.missing, true);
  assert.equal(reduceLive(initialLiveState('x1'), frame(5, delta('utuh'))).missing, false);
  // Held text that is replaced rather than joined.
  const held = reduceLive(initialLiveState('x1'), frame(4, 'plain a\n'));
  assert.equal(reduceLive(held, { ...frame(9, 'plain z\n'), output_cut: true }).missing, true);
});

test('a cut transcript is marked on every attempt that has ended, also one whose stop is unverified', () => {
  for (const over of [{ phase: 'COMPLETED' as const }, { phase: 'CANCEL_UNVERIFIED' as const, terminal: false }]) {
    const s = toAgentSession(session({}, [attempt({ ...over, output: delta('awal'), output_truncated: true })]), null, 'owner');
    assert.ok(agentOf(s).notices?.some((n) => /Transkrip tersimpan tidak lengkap/.test(n.title)), over.phase);
  }
  const running_ = toAgentSession(session({ status: 'running' }, [attempt({ phase: 'RUNNING', terminal: false, ended_ms: null, output: null, output_truncated: false })]), null, 'owner');
  assert.ok(!JSON.stringify(running_.timeline).includes('Transkrip tersimpan'));
});

test('the list is searched by name, workspace and words, and filtered by state', () => {
  const busy = running('');
  const asking = running(tool('t1', 'x'), { pending_permissions: [{ id: 'p', action: 'bash' }], attention: [{ id: 'i', kind: 'permission', state: 'OPEN' }] });
  const failed = toAgentSession(session({ status: 'failed' }, [attempt({ phase: 'FAILED' })]), null, 'owner');
  assert.equal(sessionGroup(busy, 0), 'working');
  assert.equal(sessionGroup(asking, 1), 'needs');
  assert.equal(sessionGroup(failed, 0), 'problem');
  assert.equal(sessionGroup(toAgentSession(session(), null, 'owner'), 0), 'done');
  assert.ok(matchesSession(busy, 'e03-ws') && matchesSession(busy, 'jalankan') && matchesSession(busy, 'opencode'));
  assert.ok(!matchesSession(busy, 'tidak ada'));
});

test('following the conversation only at its end', () => {
  assert.equal(atBottom({ scrollTop: 560, clientHeight: 400, scrollHeight: 1000 }), true);
  assert.equal(atBottom({ scrollTop: 200, clientHeight: 400, scrollHeight: 1000 }), false);
});

test('drafts are kept per session across a reload and leave with the account', () => {
  const kept = new Map<string, string>();
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) };
  saveDrafts(store, { a: { text: 'halo\nbaris dua', attachedFile: null }, b: { text: '', attachedFile: null } });
  assert.deepEqual(loadDrafts(store), { a: { text: 'halo\nbaris dua', attachedFile: null } });
  forgetView({ ...store, length: 0, key: () => null }, { ...store, length: 0, key: () => null });
  assert.deepEqual(loadDrafts(store), {});
});

test('Enter sends; Shift+Enter and composing do not', () => {
  const press = (over: object) => sendsOnEnter({ key: 'Enter', shiftKey: false, ...over });
  assert.equal(press({}), true);
  assert.equal(press({ shiftKey: true }), false);
  assert.equal(press({ nativeEvent: { isComposing: true } }), false);
  assert.equal(press({ key: 'a' }), false);
});

// Review of the batch: what a reconnection, a lost answer and a doubtful state may not do.
test('an empty snapshot keeps what was received and says it is not all', () => {
  const held = reduceLive(initialLiveState('x1'), frame(4, delta('satu ')));
  for (const empty of [{ ...frame(0, ''), phase: 'UNKNOWN' }, { kind: 'resync_required', cursor: { stream_seq: 0 } }]) {
    const s = reduceLive(held, empty);
    assert.equal(parseOpenCodeOutput(s.text).texts.join(''), 'satu ');
    assert.equal(s.missing, true);
    assert.equal(s.headSeq, 4);
  }
});

test('a long tail of whole lines is known to be only the end', () => {
  const tail = delta('x'.repeat(17_000));
  assert.equal(reduceLive(initialLiveState('x1'), frame(5, tail)).missing, true);
  const later = reduceLive(reduceLive(initialLiveState('x1'), frame(1, '')), frame(5, tail));
  assert.equal(later.missing, true);
});

test('a draft whose instruction the server has after all is dropped, a newer one is kept', () => {
  const drafts = { a: { text: ' deploy X ', attachedFile: null }, b: { text: 'lain', attachedFile: null } };
  assert.equal(dropSentDraft(drafts, 'a', 'deploy X').a.text, '');
  assert.equal(dropSentDraft(drafts, 'b', 'deploy X'), drafts);
});

test('no tool keeps spinning when its end could not be seen', () => {
  const two = tool('t1', 'a') + tool('t2', 'b');
  const asked = running(two, { pending_permissions: [{ id: 'p', action: 'bash' }] });
  assert.deepEqual(agentOf(asked).activities!.map((a) => a.status), ['pending', 'pending']);
  const gone = running(tool('t1', 'a'), { lifecycle: { runtime_state: 'running', executor: { state: 'disconnected' }, termination: { state: 'not_requested' }, containment: { level: 'DEGRADED' }, actions: { stop: { available: false } } } as never });
  assert.equal(agentOf(gone).activities![0].status, 'unknown');
  assert.equal(agentOf(gone).streaming, false);
  const stale = asStale(running(tool('t1', 'a')));
  assert.equal(agentOf(stale).activities![0].status, 'unknown');
  assert.equal(agentOf(stale).streaming, false);
});

test('the quota sentence belongs to a failed instruction only', () => {
  const done = toAgentSession(session({}, [attempt({ output: quota })]), null, 'owner');
  assert.doesNotMatch(agentOf(done).notices![0].title, /tidak selesai/);
});
