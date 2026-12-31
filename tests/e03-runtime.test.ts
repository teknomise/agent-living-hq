// AHQ-E03 frontend tests: event parsing, stream snapshot semantics, session mapping,
// truthful LIVE/Stop/composer states and the browser->server contract.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement, type ComponentProps } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { parseOpenCodeOutput } from '../src/lib/opencodeEvents';
import { initialLiveState, reduceLive } from '../src/lib/liveStream';
import { toAgentSession, runtimeIdentity, UNVERIFIED } from '../src/lib/runtimeSessions';
import { api, type ServerAttempt, type ServerSession } from '../src/lib/api';
import { CommunicationWorkspace } from '../src/components/CommunicationWorkspace';

// Real OpenCode v2.5.1 `run --format json` output captured from the E03 acceptance run
// (PTY CRLF line endings preserved).
const REAL_OUTPUT =
  '{"type":"step_start","timestamp":1,"sessionID":"ses_d857bcaa9ffeVm6ZYkwLsA2T2h","part":{"id":"prt_1","type":"step-start"}}\r\n' +
  '{"type":"tool_use","timestamp":2,"sessionID":"ses_d857bcaa9ffeVm6ZYkwLsA2T2h","part":{"partID":"prt_2","type":"tool","id":"call-1","tool":"write","state":{"status":"completed","input":{"path":"E03_NATIVE_PROOF.txt","content":"AGENT_HQ_E03_NATIVE_EXECUTION_OK"},"output":"Created file successfully: E03_NATIVE_PROOF.txt","title":"write","time":{"start":1797351819665,"end":1797351819729}}}}\r\n' +
  '{"type":"step_finish","timestamp":3,"sessionID":"ses_d857bcaa9ffeVm6ZYkwLsA2T2h","part":{"type":"step-finish","reason":"tool-calls","cost":0,"tokens":{"input":261,"output":35,"reasoning":57,"cache":{"read":3584,"write":0}}}}\r\n' +
  '{"type":"step_start","timestamp":4,"sessionID":"ses_d857bcaa9ffeVm6ZYkwLsA2T2h","part":{"id":"prt_3","type":"step-start"}}\r\n' +
  '{"type":"text","timestamp":5,"sessionID":"ses_d857bcaa9ffeVm6ZYkwLsA2T2h","part":{"id":"prt_4","type":"text","text":"Created `E03_NATIVE_PROOF.txt` with the exact requested content."}}\r\n' +
  '{"type":"step_finish","timestamp":6,"sessionID":"ses_d857bcaa9ffeVm6ZYkwLsA2T2h","part":{"type":"step-finish","reason":"stop","cost":0,"tokens":{"input":3898,"output":26,"reasoning":29,"cache":{"read":0,"write":0}}}}\r\n';

function attempt(over: Partial<ServerAttempt> = {}): ServerAttempt {
  return {
    attempt_id: 'ses-abcd1234-a1',
    attempt_no: 1,
    executor_session_id: 'exec-1-cp-1-1',
    command_id: 'hq-ses-abcd1234-a1',
    prompt: 'Create E03_NATIVE_PROOF.txt containing exactly AGENT_HQ_E03_NATIVE_EXECUTION_OK. Do not modify any other file.',
    phase: 'COMPLETED',
    terminal: true,
    native_session_id: 'ses_d857bcaa9ffeVm6ZYkwLsA2T2h',
    started_ms: 1797351813834,
    ended_ms: 1797351822423,
    last_seq: 6,
    output: REAL_OUTPUT,
    output_truncated: false,
    exit: { success: true, code: 0, signal: null },
    report: null,
    spawn_count: 1,
    ...over,
  };
}

function session(over: Partial<ServerSession> = {}, attempts: ServerAttempt[] = [attempt()]): ServerSession {
  return {
    id: 'ses-abcd1234',
    workspace_id: 'ws1',
    workspace_name: 'e03-ws',
    runtime: 'opencode',
    native_session_id: 'ses_d857bcaa9ffeVm6ZYkwLsA2T2h',
    model: null,
    status: 'completed',
    title: 'Create E03_NATIVE_PROOF.txt',
    created_ms: 1797351813831,
    last_activity_ms: 1797351822431,
    event_cursor: 6,
    attempts,
    ...over,
  };
}

test('parser turns the real runtime event stream into text + tool activity, nothing invented', () => {
  const run = parseOpenCodeOutput(REAL_OUTPUT);
  assert.deepEqual(run.texts, ['Created `E03_NATIVE_PROOF.txt` with the exact requested content.']);
  assert.equal(run.activities.length, 1);
  assert.equal(run.activities[0].title, 'write: E03_NATIVE_PROOF.txt');
  assert.equal(run.activities[0].status, 'done');
  assert.equal(run.activities[0].icon, 'doc');
  assert.equal(run.activities[0].duration, '64ms');
  assert.equal(run.finishReason, 'stop');
  assert.equal(run.steps, 2);
  assert.equal(run.nativeSessionId, 'ses_d857bcaa9ffeVm6ZYkwLsA2T2h');
  assert.deepEqual(run.tokens, { input: 4159, output: 61, reasoning: 86 });
  assert.equal(run.errors.length, 0);
  assert.equal(run.rawLines.length, 0);
});

test('parser keeps non-JSON output verbatim and waits for an unfinished last line while streaming', () => {
  const partial = REAL_OUTPUT + '{"type":"text","sessionID":"ses_x","part":{"text":"par';
  assert.deepEqual(parseOpenCodeOutput(partial, { complete: false }).rawLines, []);
  assert.equal(parseOpenCodeOutput(partial, { complete: true }).rawLines.length, 1);
  const raw = parseOpenCodeOutput('plain shell noise\r\n\u001b[2Kwarning: x\r\n');
  assert.deepEqual(raw.rawLines, ['plain shell noise', 'warning: x']);
  const errored = parseOpenCodeOutput('{"type":"error","error":{"name":"ProviderAuthError","data":{"message":"no key"}}}\n');
  assert.deepEqual(errored.errors, ['no key']);
});

test('stream reducer: snapshot baseline, strictly-after events, duplicates ignored, gaps reported', () => {
  let s = initialLiveState('exec-1');
  // events before any snapshot are never applied
  s = reduceLive(s, { kind: 'event', event: { stream_seq: 1, event_type: 'pty.output', payload: { text: 'X' } } });
  assert.equal(s.text, '');
  s = reduceLive(s, { kind: 'snapshot', phase: 'RUNNING', output_tail: 'AB', opencode_session_id: 'ses_n', cursor: { stream_seq: 4 } });
  assert.equal(s.text, 'AB');
  assert.equal(s.headSeq, 4);
  assert.equal(s.nativeSessionId, 'ses_n');
  // an event already covered by the snapshot must not double the transcript
  s = reduceLive(s, { kind: 'event', event: { stream_seq: 4, event_type: 'pty.output', payload: { text: 'AB' } } });
  assert.equal(s.text, 'AB');
  assert.equal(s.duplicatesIgnored, 1);
  s = reduceLive(s, { kind: 'event', event: { stream_seq: 5, event_type: 'pty.output', payload: { text: 'C' } } });
  assert.equal(s.text, 'ABC');
  s = reduceLive(s, { kind: 'event', event: { stream_seq: 5, event_type: 'pty.output', payload: { text: 'C' } } });
  assert.equal(s.text, 'ABC', 'replayed event is idempotent');
  s = reduceLive(s, { kind: 'event', event: { stream_seq: 8, event_type: 'pty.output', payload: { text: 'F' } } });
  assert.equal(s.gaps, 1, 'a skipped sequence is reported, not hidden');
  s = reduceLive(s, { kind: 'heartbeat' });
  assert.equal(s.text, 'ABCF');
  // honest resync: replaces local state with the new authoritative snapshot
  s = reduceLive(s, { kind: 'resync_required', cursor: { stream_seq: 20 }, snapshot: { phase: 'RUNNING', output_tail: 'NEW', opencode_session_id: 'ses_n' } });
  assert.equal(s.text, 'NEW');
  assert.equal(s.headSeq, 20);
  assert.equal(s.resyncs, 1);
  s = reduceLive(s, { kind: 'event', event: { stream_seq: 21, event_type: 'execution.completed', payload: {} } });
  assert.equal(s.terminalEvent, 'COMPLETED');
});

test('reload mid-run: a second connection starts from the snapshot, never duplicating text', () => {
  const frames = [
    { kind: 'snapshot', phase: 'RUNNING', output_tail: 'line1\nline2\n', cursor: { stream_seq: 3 } },
    { kind: 'event', event: { stream_seq: 3, event_type: 'pty.output', payload: { text: 'line2\n' } } },
    { kind: 'event', event: { stream_seq: 4, event_type: 'pty.output', payload: { text: 'line3\n' } } },
  ];
  const a = frames.reduce(reduceLive, initialLiveState('exec-1'));
  assert.equal(a.text, 'line1\nline2\nline3\n');
  // "reload": fresh state, new snapshot that already includes line3 (head 4)
  const b = [{ kind: 'snapshot', phase: 'RUNNING', output_tail: 'line1\nline2\nline3\n', cursor: { stream_seq: 4 } }, frames[2]].reduce(
    reduceLive,
    initialLiveState('exec-1'),
  );
  assert.equal(b.text, a.text);
});

test('session mapping: LIVE only on Executor-proven running; unknown is read-only; model UNVERIFIED', () => {
  const done = toAgentSession(session(), null, 'owner');
  assert.equal(done.status, 'idle');
  assert.equal(done.statusLabel, 'Selesai');
  assert.equal(done.sessionMeta.model, UNVERIFIED);
  assert.equal(done.runtime?.model, null);
  assert.equal(done.runtime?.canFollowUp, true);
  assert.equal(done.runtime?.running, false);
  assert.equal(done.timeline[0].kind, 'user_message');
  assert.equal(done.timeline[1].kind, 'agent_message');
  const agent = done.timeline[1];
  assert.ok(agent.kind === 'agent_message' && agent.text.includes('Created `E03_NATIVE_PROOF.txt`'));

  const running = toAgentSession(
    session({ status: 'running' }, [attempt({ terminal: false, phase: 'RUNNING', output: null, ended_ms: null })]),
    null,
    'owner',
  );
  assert.equal(running.status, 'live');
  assert.equal(running.runtime?.running, true);
  assert.equal(running.runtime?.canFollowUp, false);

  const starting = toAgentSession(
    session({ status: 'starting', native_session_id: null }, [attempt({ terminal: false, phase: 'EXECUTING', output: null, native_session_id: null, ended_ms: null })]),
    null,
    'owner',
  );
  assert.notEqual(starting.status, 'live', 'an accepted dispatch is not LIVE');

  const unknown = toAgentSession(session({ status: 'unknown' }, [attempt({ terminal: false, phase: 'UNKNOWN', output: null, ended_ms: null })]), null, 'owner');
  assert.equal(unknown.status, 'disconnected');
  assert.equal(unknown.runtime?.canFollowUp, false);
  // R4: the runtime may have exited while something it started still runs: say so, claim nothing.
  assert.ok(JSON.stringify(unknown.timeline).includes('belum terbukti berhenti'), 'unproven end is stated');
  assert.ok(!JSON.stringify(unknown).includes('memverifikasi proses bersih'), 'no verified stop is claimed');

  // R2A: an unverified stop is neither "running" nor a finished attempt: honest note, the stored
  // transcript stays visible, and a new instruction is not offered.
  const unverified = toAgentSession(
    session({ status: 'cancel_unverified' }, [
      attempt({
        terminal: false,
        phase: 'CANCEL_UNVERIFIED',
        ended_ms: null,
        blocks_new_execution: true,
        stop_verified: false,
      }),
    ]),
    null,
    'owner',
  );
  assert.equal(unverified.runtime?.running, false, 'an unverified stop is not shown as running');
  assert.equal(unverified.runtime?.canFollowUp, false, 'a new instruction is blocked');
  const unverifiedText = JSON.stringify(unverified.timeline);
  assert.ok(unverifiedText.includes('belum terverifikasi'), 'stop is not claimed as verified');
  assert.ok(unverifiedText.includes('Created'), 'the stored transcript stays visible');

  const cancelled = toAgentSession(session({ status: 'cancelled' }, [attempt({ phase: 'CANCELLED', output: '' })]), null, 'owner');
  assert.ok(JSON.stringify(cancelled.timeline).includes('dihentikan'));
  const noNative = runtimeIdentity(session({ native_session_id: null }));
  assert.equal(noNative.canFollowUp, false, 'resume refused without an observed native id');
});

test('live attempt text comes from the stream of THAT attempt only', () => {
  const live = reduceLive(initialLiveState('exec-9'), { kind: 'snapshot', phase: 'RUNNING', output_tail: REAL_OUTPUT.split('\r\n').slice(0, 2).join('\r\n') + '\r\n', cursor: { stream_seq: 3 } });
  const srv = session({ status: 'running' }, [attempt({ terminal: false, phase: 'RUNNING', output: null, ended_ms: null, executor_session_id: 'exec-9' })]);
  const mapped = toAgentSession(srv, live, 'owner');
  const agent = mapped.timeline.find((t) => t.kind === 'agent_message');
  assert.ok(agent && agent.kind === 'agent_message' && agent.activities?.length === 1);
  const other = toAgentSession(srv, { ...live, executorSessionId: 'exec-other' }, 'owner');
  assert.equal(other.timeline.some((t) => t.kind === 'agent_message'), false);
});

function commProps(sessionList: ReturnType<typeof toAgentSession>[], extra: Partial<ComponentProps<typeof CommunicationWorkspace>> = {}) {
  const noop = () => {};
  return {
    sessions: sessionList,
    activeSession: sessionList[0],
    currentUsername: 'owner',
    attentionRequests: [],
    workItems: [],
    evidenceRecords: [],
    tasks: [],
    navigatorOpen: true,
    onToggleNavigator: noop,
    inspectorOpen: true,
    onToggleInspector: noop,
    highlightedRequestId: null,
    scrollTrigger: 0,
    onSelectSession: noop,
    onFocusRequestInSession: noop,
    onSendMessage: noop,
    dock: { busy: null, onStop: noop, onCheck: noop, onReply: noop, onAttention: noop },
    onPermissionDecision: noop,
    onUserInputReply: noop,
    onResolveBlockedRequest: noop,
    onWorkReviewDecision: noop,
    ...extra,
  } as ComponentProps<typeof CommunicationWorkspace>;
}

test('Communication: LIVE badge, Stop and composer reflect evidence; identity chain is shown', () => {
  const idle = renderToStaticMarkup(createElement(CommunicationWorkspace, commProps([toAgentSession(session(), null, 'owner')])));
  assert.ok(!/>LIVE</.test(idle), 'LIVE shown for a completed session');
  assert.ok(!idle.includes('>Hentikan<'), 'Stop shown for a completed session');
  assert.ok(idle.includes('Instruksi untuk OpenCode'), 'composer open for follow-up on a completed session');
  assert.ok(idle.includes('ses_d857bcaa9ffeVm6ZYkwLsA2T2h'), 'native id visible');
  assert.ok(idle.includes('UNVERIFIED'), 'unobserved model is labelled UNVERIFIED');
  assert.ok(idle.includes('write: E03_NATIVE_PROOF.txt'.split(':')[0]) || idle.includes('aktivitas tool'));

  const runningSession = toAgentSession(
    session({ status: 'running' }, [attempt({ terminal: false, phase: 'RUNNING', output: null, ended_ms: null })]),
    null,
    'owner',
  );
  const running = renderToStaticMarkup(createElement(CommunicationWorkspace, commProps([runningSession])));
  assert.ok(/>LIVE</.test(running), 'LIVE expected for an Executor-proven running process');
  assert.ok(running.includes('>Hentikan<'));
  assert.ok(running.includes('Eksekusi sedang berjalan'), 'composer blocked while running');
  assert.ok(!running.includes('Instruksi untuk OpenCode'));
});

test('Communication: no session => the new-session form, never a fabricated session', () => {
  const html = renderToStaticMarkup(
    createElement(CommunicationWorkspace, commProps([], { activeSession: undefined, newSession: createElement('form', { 'aria-label': 'Sesi baru' }) })),
  );
  assert.ok(html.includes('aria-label="Sesi baru"'));
  assert.ok(!html.includes('data-detail-panel') && !html.includes('Context Inspector'));
});

test('browser->server contract: only workspace id, prompt and request id leave the browser', async () => {
  const calls: { url: string; init: RequestInit }[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    calls.push({ url, init });
    return new Response('{}', { status: 201, headers: { 'content-type': 'application/json' } });
  }) as typeof fetch;
  try {
    await api.createSession('ws1', 'do it', 'req-12345678');
    await api.sendMessage('ses-1', 'again', 'req-87654321');
    await api.cancelSession('ses-1');
  } finally {
    globalThis.fetch = realFetch;
  }
  assert.equal(calls[0].url, '/api/sessions');
  assert.deepEqual(JSON.parse(String(calls[0].init.body)), { workspace_id: 'ws1', prompt: 'do it', client_request_id: 'req-12345678' });
  assert.deepEqual(Object.keys(JSON.parse(String(calls[1].init.body))).sort(), ['client_request_id', 'prompt']);
  assert.equal(calls[1].url, '/api/sessions/ses-1/messages');
  assert.equal(calls[2].url, '/api/sessions/ses-1/cancel');
  for (const c of calls) {
    assert.equal((c.init.headers as Record<string, string>)['x-ahq-csrf'], '1');
    assert.equal(c.init.credentials, 'include');
    assert.ok(!/path|model|native|workdir/i.test(String(c.init.body)), 'no path/model/native id from the browser');
  }
});

// --- E03.02–E03.05: official server API transport ---------------------------------------------
// Event shapes captured from the real OpenCode v2.5.1 `opencode serve` /api/event stream.
const API_EVENTS = [
  { type: 'session.execution.started', data: { sessionID: 'ses_srv1' }, durable: { seq: 1 } },
  { type: 'session.tool.input.started', created: 1000, data: { sessionID: 'ses_srv1', id: 'tc1', name: 'edit' } },
  { type: 'session.tool.called', created: 1010, data: { sessionID: 'ses_srv1', id: 'tc1', input: { path: '/work/ws/e03-ws/G1.txt', content: 'ONE' } } },
  { type: 'permission.asked', data: { id: 'per_1', sessionID: 'ses_srv1', action: 'edit', resources: ['G1.txt'] } },
  { type: 'permission.replied', data: { sessionID: 'ses_srv1' } },
  { type: 'session.tool.success', created: 1055, data: { sessionID: 'ses_srv1', id: 'tc1', content: [{ type: 'text', text: 'Created file successfully: G1.txt' }] } },
  { type: 'session.step.ended', data: { sessionID: 'ses_srv1', finish: 'tool-calls', cost: 0, tokens: { input: 1399, output: 28, reasoning: 0 } } },
  { type: 'session.text.delta', data: { sessionID: 'ses_srv1', assistantMessageID: 'm1', ordinal: 0, delta: 'Created `G1.txt` ' } },
  { type: 'session.text.delta', data: { sessionID: 'ses_srv1', assistantMessageID: 'm1', ordinal: 0, delta: 'with exactly ONE.' } },
  { type: 'session.step.ended', data: { sessionID: 'ses_srv1', finish: 'stop', cost: 0, tokens: { input: 10, output: 5, reasoning: 0 } } },
  { type: 'session.execution.succeeded', data: { sessionID: 'ses_srv1' } },
];
const API_OUTPUT = API_EVENTS.map((e) => JSON.stringify(e)).join('\n') + '\n';

test('parser reads official server API events: text deltas merge, tool name from input.started, no unknowns', () => {
  const run = parseOpenCodeOutput(API_OUTPUT);
  assert.deepEqual(run.texts, ['Created `G1.txt` with exactly ONE.']);
  assert.equal(run.activities.length, 1);
  assert.equal(run.activities[0].title, 'edit: /work/ws/e03-ws/G1.txt');
  assert.equal(run.activities[0].status, 'done');
  assert.equal(run.activities[0].duration, '55ms');
  assert.equal(run.activities[0].detail, 'Created file successfully: G1.txt');
  assert.equal(run.steps, 2);
  assert.equal(run.finishReason, 'stop');
  assert.equal(run.tokens.input, 1409);
  assert.equal(run.nativeSessionId, 'ses_srv1');
  assert.equal(run.unknownEvents, 0);
  assert.deepEqual(run.errors, []);
  const failed = parseOpenCodeOutput(JSON.stringify({ type: 'session.execution.failed', data: { sessionID: 's', reason: 'permission rejected' } }) + '\n');
  assert.deepEqual(failed.errors, ['permission rejected']);
});

test('live stream keeps official API events as JSON lines after the snapshot head, in order, without duplicates', () => {
  let st = initialLiveState('exec-1');
  st = reduceLive(st, { kind: 'snapshot', phase: 'RUNNING', output_tail: JSON.stringify(API_EVENTS[0]) + '\n', cursor: { stream_seq: 3 }, opencode_session_id: 'ses_srv1' });
  const ev = (seq: number, e: unknown) => ({ kind: 'event', event: { stream_seq: seq, event_type: 'opencode.event', payload: { event: e } } });
  st = reduceLive(st, ev(3, API_EVENTS[1])); // at/below head: ignored
  st = reduceLive(st, ev(4, API_EVENTS[7]));
  st = reduceLive(st, ev(5, API_EVENTS[8]));
  assert.equal(st.duplicatesIgnored, 1);
  assert.equal(st.gaps, 0);
  const lines = st.text.trim().split('\n');
  assert.equal(lines.length, 3);
  assert.equal(parseOpenCodeOutput(st.text).texts[0], 'Created `G1.txt` with exactly ONE.');
  st = reduceLive(st, { kind: 'event', event: { stream_seq: 6, event_type: 'execution.completed', payload: {} } });
  assert.equal(st.terminalEvent, 'COMPLETED');
});

test('permission card appears only for a real runtime request and offers once/reject only', () => {
  const withPerm = session(
    { status: 'running', pending_permissions: [{ id: 'per_1', action: 'edit', resources: ['G1.txt'], metadata: { files: [{ file: 'G1.txt', patch: '+ONE' }] } }] },
    [attempt({ phase: 'RUNNING', terminal: false, output: null, ended_ms: 0 })],
  );
  const ui = toAgentSession(withPerm, null, 'owner');
  assert.equal(ui.runtime?.pendingPermissions.length, 1);
  assert.equal(ui.runtime?.pendingPermissions[0].patch, '+ONE');
  assert.ok((ui.workingLabel ?? '').includes('menunggu keputusan izin'));
  const html = renderToStaticMarkup(
    createElement(CommunicationWorkspace, commProps([ui])),
  );
  assert.ok(html.includes('OpenCode meminta izin: edit'));
  assert.ok(html.includes('Izinkan sekali') && html.includes('Tolak'));
  assert.ok(!/selalu|always/i.test(html.slice(html.indexOf('Permintaan izin OpenCode'))), 'no permanent-rule button');
  // No pending request => no card at all (never fabricated).
  const none = toAgentSession(session({ status: 'running' }, [attempt({ phase: 'RUNNING', terminal: false, output: null, ended_ms: 0 })]), null, 'owner');
  const htmlNone = renderToStaticMarkup(createElement(CommunicationWorkspace, commProps([none])));
  assert.ok(!htmlNone.includes('Permintaan izin OpenCode'));
  // A finished session never shows stale requests.
  const done = toAgentSession(session({ status: 'completed', pending_permissions: [{ id: 'per_9', action: 'edit' }] }), null, 'owner');
  assert.equal(done.runtime?.pendingPermissions.length, 0);
});

test('permission reply contract: only the decision leaves the browser', async () => {
  const calls: { url: string; body: string }[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    calls.push({ url, body: String(init.body) });
    return new Response('{}', { status: 200, headers: { 'content-type': 'application/json' } });
  }) as typeof fetch;
  try {
    await api.replyPermission('ses-1', 'per_1', 'once');
  } finally {
    globalThis.fetch = realFetch;
  }
  assert.equal(calls[0].url, '/api/sessions/ses-1/permissions/per_1/reply');
  assert.deepEqual(JSON.parse(calls[0].body), { decision: 'once' });
});

test('work context + evidence come from the server; completion is never acceptance', () => {
  const s = session(
    {
      status: 'completed',
      work_context: { objective: 'Perbaiki add()', scope: 'hanya mathlib.py', acceptance: 'unittest hijau', task_revision: 1 },
      acceptance: { status: 'NOT_ASSESSED', note: 'menunggu manusia' },
    },
    [
      attempt({
        evidence: { added: [], modified: [{ path: 'mathlib.py', size: 10, sha256: 'a'.repeat(64) }], removed: [], unchanged_count: 1, truncated: false },
      } as never),
    ],
  );
  const ui = toAgentSession(s, null, 'owner');
  assert.equal(ui.runtime?.workContext?.objective, 'Perbaiki add()');
  assert.equal(ui.runtime?.evidence?.modified[0].path, 'mathlib.py');
  assert.ok((ui.runtime?.acceptanceLabel ?? '').includes('belum dinilai'));
  const none = toAgentSession(session({ status: 'completed' }), null, 'owner');
  assert.equal(none.runtime?.evidence, null);
  assert.equal(none.runtime?.workContext, null);
});
