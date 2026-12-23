// AHQ-E04-B1-R3: one limited smoke test, real Chrome -> UI build -> Control Plane -> Executor -> REAL OpenCode.
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const URL_ = 'http://127.0.0.1:3917/';
const C = 'ahq-r3-smoke';
const dx = (...a) => execFileSync('docker', ['exec', C, ...a], { encoding: 'utf8' }).trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'FAIL'}  ${n}${d ? ' - ' + d : ''}`); };
(async () => {
  const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const page = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
  const frames = [];
  page.on('websocket', (ws) => ws.on('framereceived', (f) => {
    try { const m = JSON.parse(f.payload); if (m.kind !== 'heartbeat') frames.push({ kind: m.kind, seq: m.event?.stream_seq, type: m.event?.payload?.event?.type || m.event?.event_type }); } catch { /* not json */ }
  }));
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    return { status: r.status, body: await r.json().catch(() => null) };
  }, [m, p, body]);
  const seen = new Set();
  // answers every real permission request through the card in the browser
  const finish = async (sid, want) => {
    const raised = [];
    for (const t0 = Date.now(); Date.now() - t0 < 240000;) {
      const d = (await api('GET', `/sessions/${sid}`)).body;
      seen.add(d.status);
      if (d.attempts.length >= want && d.attempts[want - 1].terminal && ['completed', 'failed', 'cancelled', 'unknown'].includes(d.status)) return { d, raised };
      const p = (d.pending_permissions || [])[0];
      if (p && !raised.includes(p.id)) {
        await page.locator(`[data-request-id="${p.id}"]`).getByRole('button', { name: 'Izinkan sekali' }).click({ timeout: 20000 });
        raised.push(p.id);
      }
      await sleep(700);
    }
    throw new Error('timeout');
  };
  try {
    await page.goto(URL_);
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r3-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    const l0 = (await api('GET', '/sessions')).body.sessions;
    const sid = l0[0].id;
    const d1 = (await api('GET', `/sessions/${sid}`)).body;
    check('new browser: attempt 2 still open and waiting for a decision', d1.attempts.length === 2 && !d1.attempts[1].terminal && (d1.pending_permissions || []).length === 1, `status=${d1.status} phase=${d1.attempts[1].phase}`);
    await sleep(1500);
    const two = await finish(sid, 2);
    const d2 = two.d;
    check('follow-up on the same native session', d2.attempts.length === 2 && d2.native_session_id === d1.native_session_id && d2.attempts[1].native_session_id === d1.native_session_id && d2.status === 'completed', `status=${d2.status} attempts=${d2.attempts.length} native2=${d2.attempts[1]?.native_session_id}`);
    check('follow-up carried out', dx('cat', '/work/ws/r3-ws/R3_TWO.txt') === 'R3_TWO_OK');
    check('no duplicate spawn', dx('cat', '/work/state/spawn-count.txt') === '2' && dx('sh', '-c', 'ls /work/ws/r3-ws | sort | tr "\\n" " "').trim() === 'R3_ONE.txt R3_TWO.txt', `spawn_count=${dx('cat', '/work/state/spawn-count.txt')}`);
    check('no runtime process left', dx('sh', '-c', 'pgrep -fc "[o]pencode serve" || true') === '0');
  } catch (e) { check('script', false, String(e).slice(0, 600)); }
  await page.screenshot({ path: __dirname + '/last.png' });
  await b.close();
  console.log(`FAILED ${bad}`);
  process.exit(bad ? 1 : 0);
})();
