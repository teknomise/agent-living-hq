// E05 batch 3.1: the Communication workspace in a real Chrome with the built UI. The server is answered by
// the test itself, so everything here is a fixture: it is no evidence about a real runtime.
// The events have the shape of the official OpenCode server API, which the fake runtime of the backend
// tests also uses.
const h = require('../../e05-batch-02-1/tests/harness.cjs');
const { sleep, session, queued, tool, life, attempt, item, countsOf } = h;

let clockMs = Date.now() - 45 * 60_000;
const tick = (ms = 700) => (clockMs += ms);

/** One runtime event of a session, as a line of the transcript. */
const ev = (type, data = {}) => ({ type, created: tick(), data: { sessionID: 'ses_native', ...data } });
const say = (message, text, ordinal = 0) => ev('session.text.delta', { assistantMessageID: message, ordinal, delta: text });
const toolStart = (id, name, input) => [
  ev('session.tool.input.started', { id, name }),
  ev('session.tool.called', { id, input }),
];
const toolOk = (id, output) => ev('session.tool.success', { id, content: [{ type: 'text', text: output }] });
const toolFail = (id, message) => ev('session.tool.failed', { id, message });
const QUOTA = 'Free usage limit reached. Connect a provider or subscribe to OpenCode Go to keep going, or switch models.';
const quotaFailure = () => [
  ev('session.step.failed', { error: { type: 'provider.free-limit', message: QUOTA } }),
  ev('session.execution.failed', { error: { type: 'provider.free-limit', message: QUOTA } }),
];
const lines = (events) => events.map((e) => JSON.stringify(e) + '\n').join('');

const ANSWER = [
  '## Ringkasan perubahan\n\n',
  'Validasi sesi sekarang memeriksa **tiga hal** sebelum menerima permintaan:\n\n',
  '1. token belum kedaluwarsa,\n2. akun belum dicabut,\n3. workspace milik akun tersebut.\n\n',
  'Contoh pemakaian `requireSession`:\n\n',
  '```ts\nexport function requireSession(req: Request): Session {\n  const session = readSession(req);\n  if (!session) throw new HttpError(401, "UNAUTHORIZED");\n  if (session.expiresAt < Date.now()) throw new HttpError(401, "EXPIRED");\n  return session;\n}\n```\n\n',
  '| Kasus | Jawaban |\n|---|---|\n| Tanpa token | 401 |\n| Akun dicabut | 403 |\n\n',
  '> Catatan: uji lama tetap lulus tanpa diubah.\n',
];

/** `n` finished instructions, the newest last. */
const history = (sid, n) =>
  Array.from({ length: n }, (_, k) => {
    const no = k + 1;
    const started = tick(60_000);
    const id = `call_${sid}_${no}`;
    return {
      attempt_id: `${sid}-a${no}`, attempt_no: no, executor_session_id: `x-${sid}-${no}`, command_id: `c${no}`,
      prompt: no === 1 ? 'Periksa modul sesi dan jelaskan alurnya.\n\nSebutkan berkas yang dibaca.' : `Instruksi lanjutan ${no}: tambahkan uji untuk kasus ${no}.`,
      phase: 'COMPLETED', terminal: true, native_session_id: 'ses_native', started_ms: started,
      ended_ms: started + 40_000, last_seq: 9, output_truncated: false, exit: { success: true, code: 0 }, report: null, spawn_count: 1,
      output: lines([
        say(`m${no}a`, `Saya baca berkas sesi untuk instruksi ${no}.`),
        ...toolStart(id, 'read', { filePath: 'src/session.ts' }),
        toolOk(id, 'export function readSession(req) { /* … */ }'),
        ...(no === n ? ANSWER.map((part) => say(`m${no}b`, part, 1)) : [say(`m${no}b`, `Instruksi ${no} selesai. Uji untuk kasus itu lulus.`, 1)]),
      ]),
    };
  });

const last = (sid, no, phase, events, over = {}) => ({
  attempt_id: `${sid}-a${no}`, attempt_no: no, executor_session_id: `x-${sid}-${no}`, command_id: `c${no}`,
  prompt: 'Jalankan uji modul sesi dan perbaiki yang tidak lulus.', phase, terminal: ['COMPLETED', 'FAILED', 'CANCELLED'].includes(phase),
  native_session_id: 'ses_native', started_ms: tick(60_000), ended_ms: ['COMPLETED', 'FAILED', 'CANCELLED'].includes(phase) ? tick(30_000) : null,
  last_seq: 9, output: ['COMPLETED', 'FAILED', 'CANCELLED'].includes(phase) ? lines(events) : null, output_truncated: false,
  exit: null, report: null, spawn_count: 1, ...over,
});

/** Builds the summary and the detail of one session. `events` of an unfinished attempt go live. */
function make(i, { phase = 'COMPLETED', turns = 1, events = [], status = 'completed', lifecycle = life('ended'), over = {}, permissions = [], attempt: lastOver = {} } = {}) {
  const base = session(i, { status, lifecycle, native_session_id: `ses_native${i}`, ...over });
  const attempts = [...history(base.id, turns - 1), last(base.id, turns, phase, events, lastOver)];
  const newest = attempts[attempts.length - 1];
  const summary = {
    ...base,
    attempt_count: turns,
    latest_phase: phase,
    title: attempts[0].prompt.slice(0, 60),
    objective: attempts[0].prompt.slice(0, 160),
    attempt: {
      attempt_id: newest.attempt_id, attempt_no: turns, phase, terminal: newest.terminal,
      executor_session_id: newest.executor_session_id, started_ms: newest.started_ms, prompt: newest.prompt.slice(0, 160),
    },
  };
  const detail = { ...summary, attempts, pending_permissions: permissions };
  return { summary, detail, live: newest.terminal ? null : { id: newest.executor_session_id, text: lines(events) } };
}

function fixtures() {
  clockMs = Date.now() - 45 * 60_000;
  const actions = { stop: { available: true, reason: null }, send_message: { available: false, reason: null }, answer_permission: { available: false, reason: null } };
  const running = make(1, {
    phase: 'RUNNING', turns: 3, status: 'running', lifecycle: life('running'), over: { activity: tool('command') },
    events: [
      say('r1', 'Saya jalankan uji modul sesi dulu.'),
      ...toolStart('call_run_read', 'read', { filePath: 'tests/session.test.ts' }),
      toolOk('call_run_read', 'test("menolak token kedaluwarsa", …)'),
      ...toolStart('call_run_test', 'bash', { command: 'npm test -- session' }),
    ],
  });
  const asking = make(2, {
    phase: 'RUNNING', status: 'running', lifecycle: life('waiting_permission'), over: { activity: tool('writing') },
    events: [say('p1', 'Saya perlu mengubah berkas sesi.'), ...toolStart('call_perm', 'edit', { filePath: 'src/session.ts' })],
    permissions: [{ id: 'per_fixture1', action: 'edit', resources: ['src/session.ts'], metadata: { files: [{ file: 'src/session.ts', patch: '@@ -1,2 +1,3 @@\n export function requireSession(req) {\n+  if (!req) throw new Error("no request");\n' }] } }],
  });
  asking.summary.attention = asking.detail.attention = [{ id: `att_${asking.summary.id}_1`, kind: 'permission', state: 'OPEN' }];
  const failed = make(3, {
    phase: 'FAILED', status: 'failed',
    lifecycle: { ...life('ended'), failure: { code: 'RUNTIME_REPORTED_FAILURE' } },
    events: [say('f1', 'Saya mulai dengan membaca berkas.'), ...toolStart('call_quota', 'read', { filePath: 'src/session.ts' }), ...quotaFailure()],
  });
  const unsure = make(4, {
    phase: 'UNKNOWN', status: 'unknown',
    lifecycle: { ...life('unverified'), failure: { code: 'EXECUTOR_REPLACED', since_ms: Date.now() }, actions },
    events: [say('u1', 'Perintah build sedang saya jalankan.'), ...toolStart('call_lost', 'bash', { command: 'npm run build' })],
  });
  unsure.detail.attempts[0].output = unsure.live.text;
  const finished = make(5, { turns: 2, events: [say('z1', 'Uji untuk kasus itu lulus.')] });
  const longTalk = make(6, { turns: 14 });
  const waiting = make(7, { phase: 'QUEUED', status: 'queued', lifecycle: life('queued') });
  waiting.summary.queue = waiting.detail.queue = queued(7).queue;
  waiting.detail.attempts[0].executor_session_id = null;
  const broken = make(8, {
    phase: 'COMPLETED',
    events: [...toolStart('call_bad', 'bash', { command: 'npm run lint' }), toolFail('call_bad', 'exit code 2: 3 errors'), say('b1', 'Lint menemukan 3 galat; saya belum memperbaikinya.')],
  });
  const all = { running, asking, failed, unsure, finished, longTalk, waiting, broken };
  const items = [item(asking.summary)];
  return { all, items };
}

/** A page with a server the test plays. */
async function comms(browser, { viewport = { width: 1440, height: 900 }, scale = 1, state = fixtures(), ...rest } = {}) {
  const context = await browser.newContext({ viewport, deviceScaleFactor: scale, ...rest });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (e) => { errors.push(String(e)); console.log('PAGEERROR ' + String(e.stack || e).slice(0, 600)); });
  const list = () => Object.values(state.all);
  const posts = [];
  let seq = 0;
  let socket = null;
  const attemptSockets = new Map();
  /** Answers of the next writes: a function (body) => {status, json}, or 'abort' for a lost answer. */
  const answers = [];
  const summaries = () => list().map((s, k) => ({ ordinal: k + 1, ...s.summary }));
  const snapshot = () => JSON.stringify({
    kind: 'snapshot', seq: ++seq, principal: state.principal ?? 'owner', sessions: summaries(), next: null,
    counts: countsOf(summaries(), state.items), attention: { items: state.items }, executor: 'responsive',
  });
  await page.route('**/api/**', async (route) => {
    const req = route.request();
    const p = new URL(req.url()).pathname.replace('/api', '');
    if (req.method() !== 'GET') {
      const body = req.postDataJSON?.() ?? null;
      posts.push({ path: `${req.method()} ${p}`, body });
      const next = answers.shift();
      if (next === 'abort') return route.abort();
      if (next) {
        const a = await next(body, p);
        if (a) return route.fulfill(a);
      }
    }
    const one = p.startsWith('/sessions/') && list().find((s) => p === `/sessions/${s.summary.id}` || p.startsWith(`/sessions/${s.summary.id}/`));
    if (one && p.endsWith('/continuity')) return route.fulfill({ json: { attempt_id: null, phase: null, checkpoint: null, workspace: null, runtime: null, provider: [], conditions: [], actions: [], continuity: { level: 'none', note: 'Data tiruan: belum ada checkpoint.' } } });
    if (p === '/me' && state.loggedOut) return route.fulfill({ status: 401, json: { error: 'unauthorized', code: 'UNAUTHENTICATED' } });
    // What the server knows of an earlier request: nothing, unless the test says it arrived.
    if (p.startsWith('/requests/')) return route.fulfill({ json: { found: Boolean(state.arrived) } });
    const body = one ? { ordinal: list().indexOf(one) + 1, ...one.detail } : {
      '/me': { principal: state.principal ?? 'owner', workspace_id: 'w1' },
      '/workspaces': { workspaces: [{ id: 'w1', name: 'e07-ws', canonical_path: '/w' }] },
      '/healthz': { status: 'ok', journal: true },
      '/sessions': { sessions: summaries(), next: null, counts: countsOf(summaries(), state.items) },
      '/attention': { items: state.items },
      '/agent-profile': state.profile,
    }[p];
    if (!body) return route.fulfill({ status: 404, json: { error: 'not in this fixture' } });
    return route.fulfill({ json: body });
  });
  await page.routeWebSocket('**/api/ws/workspace*', (ws) => {
    // A server that is away takes no connection.
    if (state.down) { ws.close(); return; }
    socket = ws;
    const ping = setInterval(() => { try { ws.send('{"kind":"ping"}'); } catch { clearInterval(ping); } }, 4000);
    ping.unref();
    ws.send(snapshot());
  });
  // The stream of one running attempt: a snapshot with at most the last 16 KiB, then what comes after.
  await page.routeWebSocket(/\/api\/ws\?session_id=/, (ws) => {
    const id = new URL(ws.url()).searchParams.get('session_id');
    const live = list().find((s) => s.live?.id === id)?.live;
    if (!live) return;
    live.seq ??= 10;
    attemptSockets.set(id, ws);
    ws.send(JSON.stringify({ kind: 'snapshot', cursor: { stream_seq: live.seq }, phase: 'RUNNING', output_tail: live.text.slice(-16384) }));
  });
  /** What the runtime of a running session says next. */
  const stream = (s, event) => {
    s.live.seq = (s.live.seq ?? 10) + 1;
    s.live.text += JSON.stringify(event) + '\n';
    attemptSockets.get(s.live.id)?.send(JSON.stringify({ kind: 'event', event: { stream_seq: s.live.seq, event_type: 'opencode.event', payload: { event } } }));
  };
  const publish = () => { for (const s of list()) { s.summary.registry_rev++; s.detail.registry_rev = s.summary.registry_rev; } socket?.send(snapshot()); };
  const dropStreams = () => { for (const ws of attemptSockets.values()) ws.close(); attemptSockets.clear(); };
  const start = async () => {
    await page.goto(`http://127.0.0.1:${h.PORT}/`);
    await page.waitForSelector('select[aria-label=Workspace]', { timeout: 30000 });
    await page.getByRole('tab', { name: /Comms/ }).first().click();
    await sleep(800);
  };
  return { context, page, errors, posts, answers, state, start, stream, publish, dropStreams, drop: () => socket?.close() };
}

module.exports = { ...h, comms, fixtures, make, ev, say, toolStart, toolOk, toolFail, lines, ANSWER, QUOTA, quotaFailure };
