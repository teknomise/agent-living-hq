// E05 batch 2.1: the office in a real Chrome with the built UI. The server is answered by the test itself,
// so every number here is a fixture: it is no evidence of parallel native execution.
// The played server of both fixture scripts.
const { chromium } = require('playwright-core');
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');
const R = path.resolve(__dirname, '../../../..');
const OUT = process.env.SHOTS;
const PORT = Number(process.env.PORT || 3924);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };

const attempt = (id, phase) => ({ attempt_id: `a-${id}`, attempt_no: 1, phase, terminal: ['COMPLETED', 'FAILED', 'CANCELLED'].includes(phase), executor_session_id: 'e', started_ms: Date.now() });
const life = (runtime_state, executor = 'responsive') => ({
  runtime_state, runtime_liveness: 'alive', executor: { state: executor, since_ms: null, last_heartbeat_ms: null, instance_id: 'x' },
  freshness: 'fresh', termination: { state: 'not_requested', forced: null, ended_by: null }, containment: { level: 'DEGRADED' }, failure: null,
  actions: { stop: { available: true, reason: null }, send_message: { available: false, reason: null }, answer_permission: { available: false, reason: null } },
});
const session = (i, over = {}) => {
  const id = `ses_${(i * 2654435761 % 65536).toString(16).padStart(4, '0')}${String(i).padStart(4, '0')}`;
  return {
    id, workspace_id: 'w1', workspace_name: 'e07-ws', runtime: 'opencode', native_session_id: `n${i}`, model: 'opencode/fixture',
    status: 'running', title: `Pekerjaan ${i}`, objective: `Pekerjaan ${i}: rapikan modul contoh`, created_ms: 1000 + i, last_activity_ms: Date.now(),
    event_cursor: 0, registry_rev: 1, attention: [], freshness: 'fresh', attempt_count: 1, attempt: attempt(id, 'RUNNING'), lifecycle: life('running'), activity: null, ...over,
  };
};
const queued = (i, reason = 'EXECUTION_SLOT_EXHAUSTED') => session(i, {
  status: 'queued', lifecycle: life('queued'), attempt: attempt('q' + i, 'QUEUED'),
  queue: { entry_id: 'e' + i, attempt_id: 'a' + i, state: 'WAITING', position: i, priority: 0, enqueued_ms: 1, decided_ms: null, reason, reasons: [{ code: reason }] },
});
const tool = (kind) => ({ kind, since_ms: Date.now(), ended_ms: null });
// A mix of what an office can hold.
const crowd = (n) => Array.from({ length: n }, (_, k) => {
  const i = k + 1;
  if (k % 5 === 0) return session(i, { activity: tool(['writing', 'reading', 'test', 'command'][(k / 5) % 4]) });
  if (k % 11 === 3) return session(i, { status: 'unknown', lifecycle: life('unverified') });
  if (k % 7 === 2) return session(i, { status: 'completed', attempt: attempt('c' + i, 'COMPLETED'), lifecycle: life('ended') });
  return queued(i);
});
const countsOf = (all, items) => ({
  total: all.length, working: all.filter((s) => s.status === 'running').length, queued: all.filter((s) => s.status === 'queued').length,
  disturbed: all.filter((s) => s.status === 'unknown').length, needs_you: items.length, needs_you_sessions: new Set(items.map((i) => i.session_id)).size,
});
const item = (s, kind = 'permission', n = 1) => ({
  id: `att_${s.id}_${n}`, session_id: s.id, kind, state: 'OPEN', reason: 'Izin untuk mengubah berkas', created_ms: Date.now(),
  native_request_id: 'per_1', attempt_id: s.attempt.attempt_id, actions: ['open'], detail: {},
});

/** A page with a server the test plays. `show` pushes a new whole state. */
async function office(browser, { viewport = { width: 1440, height: 900 }, scale = 1, ...rest } = {}) {
  const context = await browser.newContext({ viewport, deviceScaleFactor: scale, ...rest });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (e) => { errors.push(String(e)); console.log('PAGEERROR ' + String(e.stack || e).slice(0, 600)); });
  let state = { sessions: [], items: [] };
  let seq = 0;
  let socket = null;
  let connections = 0;
  const posts = [];
  const snapshot = () => JSON.stringify({
    kind: 'snapshot', seq: ++seq, principal: 'owner', sessions: state.sessions.map((s) => ({ ordinal: s.created_ms - 1000, ...s })), next: null,
    counts: countsOf(state.sessions, state.items), attention: { items: state.items }, executor: 'responsive',
  });
  await page.route('**/api/**', (route) => {
    const p = new URL(route.request().url()).pathname.replace('/api', '');
    if (route.request().method() !== 'GET') posts.push(`${route.request().method()} ${p}`);
    if (p.startsWith('/sessions/') && p.split('/').length > 3) return route.fulfill({ status: 404, json: { error: 'not in this fixture' } });
    const one = p.startsWith('/sessions/') && state.sessions.find((s) => p === `/sessions/${s.id}`);
    const asking = one && (one.attention ?? []).some((a) => a.kind === 'permission');
    const body = one ? { ...one, attempts: [], pending_permissions: asking ? [{ id: 'per_fixture1', action: 'edit', resources: ['src/modul.ts'] }] : [] } : {
      '/me': { principal: 'owner', workspace_id: 'w1' },
      '/workspaces': { workspaces: [{ id: 'w1', name: 'e07-ws', canonical_path: '/w' }] },
      '/healthz': { status: 'ok', journal: true },
      '/sessions': { sessions: state.sessions, next: null, counts: countsOf(state.sessions, state.items) },
      '/attention': { items: state.items },
    }[p];
    if (!body) return route.fulfill({ status: 404, json: { error: 'not in this fixture' } });
    return route.fulfill({ json: body });
  });
  await page.routeWebSocket('**/api/ws/workspace*', (ws) => {
    connections++;
    socket = ws;
    // As the server does: silence for long means the connection is gone.
    const ping = setInterval(() => { try { ws.send('{"kind":"ping"}'); } catch { clearInterval(ping); } }, 4000);
    ping.unref();
    ws.send(snapshot());
  });
  const show = (sessions, items = []) => {
    state = { sessions, items };
    socket?.send(snapshot());
  };
  const start = async (sessions = [], items = []) => {
    state = { sessions, items };
    await page.goto(`http://127.0.0.1:${PORT}/`);
    await page.waitForSelector('select[aria-label=Workspace]', { timeout: 30000 });
    await page.getByRole('tab', { name: /Office/ }).first().click();
    await page.waitForSelector('image[href="/assets/office-floorplan-standby.png"]');
    await sleep(600);
  };
  const drop = () => { socket?.close(); };
  return { context, page, errors, posts, show, start, drop, connections: () => connections };
}

const seen = (page) => page.evaluate(() => ({
  characters: [...document.querySelectorAll('[data-character]')].map((e) => {
    const r = e.getBoundingClientRect();
    return { at: e.closest('.hq-walker').getAttribute('transform'), id: e.getAttribute('data-character'), room: e.getAttribute('data-room'), activity: e.getAttribute('data-activity'), motion: e.getAttribute('data-motion'), x: Math.round(r.x), y: Math.round(r.y), label: e.getAttribute('aria-label') };
  }),
  hidden: [...document.querySelectorAll('[data-overflow]')].reduce((n, e) => n + Number(e.textContent.replace('+', '')), 0),
  attention: [...document.querySelectorAll('[data-attention]')].map((e) => e.getAttribute('data-attention')),
}));

const fps = (page, ms = 3000) => page.evaluate((ms) => new Promise((done) => {
  let n = 0;
  const t0 = performance.now();
  const step = (t) => {
    n++;
    if (t - t0 < ms) requestAnimationFrame(step);
    else done(Math.round((n * 1000) / (t - t0)));
  };
  requestAnimationFrame(step);
}), ms);

const serve = () => spawn('node', [`${R}/node_modules/vite/bin/vite.js`, 'preview', '--host', '127.0.0.1', '--port', String(PORT), '--strictPort'], { cwd: R, stdio: 'ignore' });
const chrome = () => chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });

module.exports = { R, OUT, PORT, sleep, attempt, life, session, queued, tool, crowd, countsOf, item, office, seen, fps, serve, chrome };
