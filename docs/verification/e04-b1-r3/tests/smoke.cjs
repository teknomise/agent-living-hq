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
      if (d.attempts.length >= want && ['completed', 'failed', 'cancelled', 'unknown'].includes(d.status)) return { d, raised };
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
    const reg = await api('POST', '/workspaces', { name: 'r3-ws' });
    check('workspace registered', reg.status === 201);
    await page.reload();
    await page.waitForSelector('select[aria-label=Workspace]');
    await page.selectOption('select[aria-label=Workspace]', { label: 'r3-ws' });
    await sleep(600);
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    await page.fill('textarea[aria-label="Instruksi pekerjaan"]', 'Create R3_ONE.txt containing exactly R3_ONE_OK. Do not modify any other file.');
    await page.getByRole('button', { name: 'Mulai sesi' }).click();
    let list; for (let i = 0; i < 60; i++) { list = (await api('GET', '/sessions')).body.sessions; if (list.length) break; await sleep(500); }
    check('session created from the browser', list.length === 1);
    const sid = list[0].id;
    const one = await finish(sid, 1);
    const d1 = one.d, a1 = d1.attempts[0];
    check('HQ id and native id registered, distinct', /^ses-/.test(d1.id) && /^ses_/.test(d1.native_session_id || ''), `hq=${d1.id} native=${d1.native_session_id} exec=${a1.executor_session_id} instance=${a1.executor_instance_id}`);
    check('model stated by the runtime', !!d1.model, `model=${d1.model}`);
    check('execution status', d1.status === 'completed' && a1.report?.status === 'VerifiedCleanWithinSession', `status=${d1.status} seen=${[...seen]} permissions=${one.raised.length}`);
    check('instruction carried out', dx('cat', '/work/ws/r3-ws/R3_ONE.txt') === 'R3_ONE_OK');
    const live = frames.filter((f) => f.kind === 'event');
    check('events streamed over the WebSocket', live.length > 0, `frames=${frames.length} events=${live.length} types=${[...new Set(live.map((f) => f.type))].slice(0, 12)}`);
    check('evidence stored', a1.evidence?.added?.length === 1 && a1.evidence.added[0].path === 'R3_ONE.txt', JSON.stringify(a1.evidence?.added));
    await page.reload();
    await page.waitForSelector('select[aria-label=Workspace]');
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    await sleep(2500);
    const text = await page.locator('body').innerText();
    const d1b = (await api('GET', `/sessions/${sid}`)).body;
    check('after reload: same session, same native id, shown in the UI', d1b.native_session_id === d1.native_session_id && text.includes('R3_ONE.txt'));
    const box = page.locator('textarea:visible').last();
    await box.fill('Create R3_TWO.txt containing exactly R3_TWO_OK. Do not modify any other file.');
    await box.press('Enter');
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
