// E05.03: the office in a real Chrome with the built UI. The server is answered by the test itself,
// so every number here is a fixture: it is no evidence of parallel native execution.
// usage: npm run build && NODE_PATH=<with playwright-core> SHOTS=<dir> node office.cjs
const { chromium } = require('playwright-core');
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');
const R = path.resolve(__dirname, '../../../..');
const OUT = process.env.SHOTS;
const PORT = 3923;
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
    kind: 'snapshot', seq: ++seq, principal: 'owner', sessions: state.sessions, next: null,
    counts: countsOf(state.sessions, state.items), attention: { items: state.items }, executor: 'responsive',
  });
  await page.route('**/api/**', (route) => {
    const p = new URL(route.request().url()).pathname.replace('/api', '');
    if (route.request().method() !== 'GET') posts.push(`${route.request().method()} ${p}`);
    if (p.startsWith('/sessions/') && p.split('/').length > 3) return route.fulfill({ status: 404, json: { error: 'not in this fixture' } });
    const one = p.startsWith('/sessions/') && state.sessions.find((s) => p === `/sessions/${s.id}`);
    const body = one ? { ...one, attempts: [], pending_permissions: [] } : {
      '/me': { principal: 'owner', workspace_id: 'w1' },
      '/workspaces': { workspaces: [{ id: 'w1', name: 'e07-ws', canonical_path: '/w' }] },
      '/healthz': { status: 'ok', journal: true },
      '/sessions': { sessions: state.sessions, next: null, counts: countsOf(state.sessions, state.items) },
      '/attention': { items: state.items },
    }[p];
    if (!body) return route.fulfill({ status: 404, json: { error: 'not in this fixture' } });
    return route.fulfill({ json: body });
  });
  await page.routeWebSocket('**/api/ws/workspace', (ws) => {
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

const shot = async (page, name) => {
  for (const [w, h] of [[1440, 900], [1280, 800]]) {
    await page.setViewportSize({ width: w, height: h });
    await sleep(500);
    await page.screenshot({ path: `${OUT}/${name}-${w}x${h}.png` });
  }
  await page.setViewportSize({ width: 1440, height: 900 });
  await sleep(300);
};

(async () => {
  const server = spawn('node', [`${R}/node_modules/vite/bin/vite.js`, 'preview', '--host', '127.0.0.1', '--port', String(PORT), '--strictPort'], { cwd: R, stdio: 'ignore' });
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const perf = { device: `headless Chrome ${browser.version()}, 1440x900, software rendering, ${require('os').cpus().length} CPU, load ${require('os').loadavg()[0].toFixed(1)}` };
  try {
    await sleep(2000);
    const ui = await office(browser);
    const { page, show } = ui;
    await ui.start();

    for (const n of [0, 1, 3, 10, 25, 50]) {
      const all = crowd(n);
      show(all);
      await sleep(600);
      await page.waitForFunction(() => [...document.querySelectorAll('.hq-walker')].every((e) => !e.dataset.walking), null, { timeout: 20000 });
      const s = await seen(page);
      const spots = new Set(s.characters.map((c) => c.at));
      check(`T22 T17 ${n} characters: none missing, none on the same spot`, s.characters.length + s.hidden === n && spots.size === s.characters.length, `${s.characters.length} drawn + ${s.hidden} counted`);
      if (n === 10) await shot(page, '11-office-ten-agents-fixture');
      if (n === 50) await shot(page, '12-office-fifty-agents-fixture');
    }
    if ((await seen(page)).hidden > 0) {
      await page.locator('[data-overflow]').first().click();
      const listed = await page.locator('[aria-label="Agen lain di ruangan ini"] button').count();
      check('T22 the counted ones can be listed and opened', listed > 0, `${listed}`);
      await page.keyboard.press('Escape');
    }
    const text = await page.evaluate(() => document.body.innerText);
    check('T20 no example data in the office', !/agent-hq #9ab1|Claude · agent-hq|EIFS|DEMO/.test(text));
    check('T15 history long ended is not drawn', await (async () => {
      show([session(1, { status: 'completed', last_activity_ms: Date.now() - 3600_000, attempt: attempt('old', 'COMPLETED'), lifecycle: life('ended') })]);
      await sleep(600);
      return (await seen(page)).characters.length === 0;
    })());

    // Identity and room.
    const a = session(1, { activity: tool('writing') });
    const b = queued(2);
    show([a, b]);
    await sleep(4000);
    let s = await seen(page);
    const of = (id) => s.characters.find((c) => c.id === id);
    check('T01 T02 T03 two sessions of one workspace are two characters', s.characters.length === 2);
    check('T08 the queued one waits in the waiting area', of(b.id)?.room === 'waiting' && of(a.id)?.room === 'development', `${of(a.id)?.room} ${of(b.id)?.room}`);
    await page.reload();
    await page.waitForSelector('[data-character]');
    await sleep(800);
    const again = await seen(page);
    check('T04 a reload keeps the identity', JSON.stringify(again.characters.map((c) => c.label).sort()) === JSON.stringify(s.characters.map((c) => c.label).sort()));
    const before = ui.connections();
    ui.drop();
    await sleep(2500);
    s = await seen(page);
    check('T05 a reconnect makes no double', ui.connections() > before && s.characters.length === 2, `connections ${ui.connections()}`);

    // Status and tool follow the server.
    for (const [kind, room] of [['reading', 'research'], ['test', 'operations'], ['writing', 'development']]) {
      const t0 = Date.now();
      show([{ ...a, activity: tool(kind) }, b]);
      await page.waitForSelector(`[data-character="${a.id}"][data-activity="${kind}"]`);
      perf[`update_${kind}_ms`] = Date.now() - t0;
      await sleep(3500);
      s = await seen(page);
      check(`T06 T07 ${kind} is shown in ${room} when the server says it`, of(a.id).room === room, of(a.id).room);
    }
    show([a, b]);
    s = await seen(page);
    await sleep(4000);
    const stillness = (x) => JSON.stringify(x.characters.map((c) => [c.id, c.activity, c.room]));
    const first = stillness(await seen(page));
    await sleep(4000);
    check('T18 animation changes nothing by itself', stillness(await seen(page)) === first);

    // Disconnected and unknown.
    const lost = session(3, { status: 'unknown', lifecycle: life('unverified') });
    const cut = session(4, { lifecycle: life('running', 'disconnected') });
    show([a, b, lost, cut]);
    await sleep(5000);
    s = await seen(page);
    check('T09 unknown and disconnected stand apart from the queue and do not move', [lost.id, cut.id].every((id) => of(id).room === 'command' && of(id).motion === 'none'), JSON.stringify([of(lost.id).activity, of(cut.id).activity]));

    // Attention.
    const asking = { ...a, lifecycle: life('waiting_permission'), attention: [{ id: `att_${a.id}_1`, kind: 'permission', state: 'OPEN' }] };
    let t0 = Date.now();
    show([asking, b], [item(a)]);
    await page.waitForSelector(`[data-attention="att_${a.id}_1"]`);
    perf.attention_shown_ms = Date.now() - t0;
    s = await seen(page);
    check('T10 the mark is on the one who asks and on no queued one', s.attention.length === 1 && s.characters.find((c) => c.id === a.id).label.includes('Permintaan izin'));
    await page.locator('[data-attention]').click({ force: true });
    await sleep(600);
    const chosen = () => page.evaluate(() => JSON.parse(sessionStorage.getItem('ahq.ui.v1') || '{}').sessionId);
    check('the mark opens the request of that session', (await chosen()) === a.id);
    t0 = Date.now();
    show([a, b], []);
    await page.waitForSelector('[data-attention]', { state: 'detached' });
    perf.attention_cleared_ms = Date.now() - t0;
    check('T11 the mark leaves when the server says it is decided', (await seen(page)).attention.length === 0);

    // Card and selection.
    await page.getByRole('button', { name: /close|tutup/i }).first().click({ timeout: 1000 }).catch(() => {});
    await page.mouse.move(2, 2);
    await page.locator(`[data-character="${b.id}"]`).hover({ force: true });
    const card = page.locator('[data-agent-card]');
    await card.waitFor({ timeout: 3000 });
    const overlap = async (id) => page.evaluate((id) => {
      const c = document.querySelector(`[data-character="${id}"]`).getBoundingClientRect();
      const d = document.querySelector('[data-agent-card]').getBoundingClientRect();
      return {
        covers: c.left < d.right && d.left < c.right && c.top < d.bottom && d.top < c.bottom,
        inside: d.left >= 0 && d.top >= 0 && d.right <= innerWidth && d.bottom <= innerHeight,
      };
    }, id);
    const o = await overlap(b.id);
    const words = await card.innerText();
    check('T12 the card is of the one pointed at', words.includes(b.id.slice(4, 8).toUpperCase()) && words.includes('Mengantre') && words.includes(b.objective), words.replace(/\n/g, ' | '));
    check('the card does not cover its character and stays in view', !o.covers && o.inside, JSON.stringify(o));
    await shot(page, '04-fixture-hover-card');
    await page.mouse.move(2, 2);
    await card.waitFor({ state: 'detached', timeout: 3000 });
    await page.locator(`[data-character="${b.id}"]`).click({ force: true });
    await sleep(800);
    check('T13 a click selects that session and opens its panel', (await chosen()) === b.id && (await page.locator(`[data-character="${b.id}"][aria-pressed=true]`).count()) === 1 && (await page.locator('aside').count()) > 0);
    check('selecting starts nothing', ui.posts.filter((p) => /\/sessions/.test(p)).length === 0, ui.posts.join(','));
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    await sleep(600);
    let t = Date.now();
    await page.getByRole('tab', { name: /Office/ }).first().click();
    await page.waitForSelector(`[data-character="${b.id}"]`);
    perf.mode_switch_ms = Date.now() - t;
    check('T14 the selection stays over a change of mode', (await chosen()) === b.id && (await page.locator(`[data-character="${b.id}"][aria-pressed=true]`).count()) === 1);
    await page.locator(`[data-character="${a.id}"]`).focus();
    await card.waitFor({ timeout: 3000 });
    await page.keyboard.press('Enter');
    await sleep(500);
    check('keyboard: focus shows the card and Enter selects', (await chosen()) === a.id);
    await card.getByRole('button', { name: 'Buka percakapan' }).click();
    await sleep(500);
    check('the card leads to Communication of that session', (await page.locator('[data-character]').count()) === 0 && (await chosen()) === a.id);
    await page.getByRole('tab', { name: /Office/ }).first().click();

    // Old data is not live.
    show([a, b]);
    await sleep(600);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await page.route('**/api/**', (route) => route.fulfill({ status: 502, body: '' }));
    await page.routeWebSocket('**/api/ws/workspace', (ws) => ws.close());
    ui.drop();
    await page.getByText('DATA LAMA').first().waitFor({ timeout: 20000 });
    await sleep(800);
    s = await seen(page);
    const badges = await page.$$eval('[data-session-badge]', (e) => e.map((x) => x.textContent));
    check('T16 old data: nothing moves and nothing says LIVE', s.characters.every((c) => c.motion === 'none' && c.label.includes('Data lama')) && !badges.includes('LIVE') && (await page.getByText('LIVE', { exact: true }).count()) === 0, JSON.stringify(badges));
    await shot(page, '10-fixture-data-stale');
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
    await ui.context.close();

    // Reduced motion and touch.
    const calm = await office(browser, { reducedMotion: 'reduce', hasTouch: true });
    await calm.start([session(1, { activity: tool('writing') })]);
    calm.show([session(1, { activity: tool('reading') }), queued(2)]);
    await sleep(2500);
    const moving = await calm.page.evaluate(() => ({
      animations: document.getAnimations().filter((x) => x.playState === 'running' && /hq-(char|attention)/.test(x.animationName || '')).length,
      walking: [...document.querySelectorAll('.hq-walker')].filter((e) => e.dataset.walking).length,
    }));
    check('T19 reduced motion: nothing bobs or walks', moving.animations === 0 && moving.walking === 0, JSON.stringify(moving));
    await calm.page.locator('[data-character]').first().tap({ force: true });
    check('touch: a tap opens the card', (await calm.page.locator('[data-agent-card]').count()) === 1);
    await calm.context.close();

    // Performance with a full office.
    const big = await office(browser);
    await big.start(crowd(50));
    await sleep(3000);
    const cdp = await big.context.newCDPSession(big.page);
    await cdp.send('Performance.enable');
    const metrics = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
    const collect = async () => { await cdp.send('HeapProfiler.collectGarbage'); return metrics(); };
    const m0 = await collect();
    perf.fps_50_standing = await fps(big.page);
    const m1 = await metrics();
    perf.cpu_share_50_standing = Number((((m1.TaskDuration - m0.TaskDuration) / (m1.Timestamp - m0.Timestamp))).toFixed(2));
    const moved = crowd(50).map((x, k) => (x.status === 'queued' && k % 2 ? session(k + 1, { activity: tool('reading') }) : x));
    big.show(moved);
    perf.fps_50_walking = await fps(big.page);
    for (let i = 0; i < 60; i++) {
      big.show(i % 2 ? moved : crowd(50));
      await sleep(100);
    }
    await sleep(3000);
    const m2 = await collect();
    for (let i = 0; i < 60; i++) {
      big.show(i % 2 ? moved : crowd(50));
      await sleep(100);
    }
    await sleep(3000);
    const m3 = await collect();
    perf.heap_mb = [m0, m2, m3].map((m) => Number((m.JSHeapUsedSize / 1048576).toFixed(1)));
    perf.dom_nodes = [m0.Nodes, m2.Nodes, m3.Nodes];
    const idle = await office(browser);
    await idle.start();
    perf.fps_empty = await fps(idle.page);
    await big.context.close();
    await idle.context.close();
    const small = await office(browser);
    await small.start([session(1, { activity: tool('writing') }), queued(2), queued(3)]);
    await sleep(1500);
    perf.fps_3 = await fps(small.page);
    await small.context.close();
    console.log('PERF ' + JSON.stringify(perf));
    check('T24 attention shown within 300 ms of the frame', perf.attention_shown_ms <= 300, `${perf.attention_shown_ms} ms`);
    check('at least 30 FPS with 50 characters on this machine', perf.fps_50_standing >= 30 && perf.fps_50_walking >= 30, `${perf.fps_50_standing}/${perf.fps_50_walking}`);
  } catch (e) {
    check('script', false, String(e).slice(0, 900));
    for (const c of browser.contexts()) await c.pages()[0]?.screenshot({ path: `${OUT}/99-trouble.png` }).catch(() => {});
  } finally {
    await browser.close();
    server.kill();
  }
  fs.writeFileSync(path.join(OUT, 'perf-office.json'), JSON.stringify(perf, null, 2));
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
