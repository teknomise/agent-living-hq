// AHQ-E04-B1-R4: limited smoke test. Real Chrome -> UI build -> Control Plane -> Executor -> REAL OpenCode.
// Normal flow, follow-up, then Stop while a real shell tool is running.
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const URL_ = 'http://127.0.0.1:3917/', C = 'ahq-r4-smoke', WS = '/work/ws/r4-ws';
const dx = (...a) => execFileSync('docker', ['exec', C, ...a], { encoding: 'utf8' }).trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const info = (n, d) => console.log(`INFO  ${n} - ${d}`);
const brief = (r) => r && JSON.stringify({ status: r.status, ended_by: r.ended_by, subtree_verified: r.subtree_verified, escaped: r.escaped, unattributed: r.unattributed });
(async () => {
  const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const page = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    return { status: r.status, body: await r.json().catch(() => null) };
  }, [m, p, body]);
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const raised = new Set();
  // answers every real permission request through the card in the browser until `done(session)`
  const until = async (sid, done, ms = 180000) => {
    for (const t0 = Date.now(); Date.now() - t0 < ms;) {
      const d = await get(sid);
      if (done(d)) return d;
      const p = (d.pending_permissions || [])[0];
      if (p && !raised.has(p.id)) {
        await page.locator(`[data-request-id="${p.id}"]`).getByRole('button', { name: 'Izinkan sekali' }).click({ timeout: 20000 });
        raised.add(p.id);
      }
      await sleep(400);
    }
    throw new Error('timeout ' + JSON.stringify((await get(sid)).attempts.map((a) => [a.phase, a.note])));
  };
  const say = async (t) => { const box = page.locator('textarea:visible').last(); await box.fill(t); await box.press('Enter'); };
  const sleepers = () => dx('sh', '-c', 'pgrep -fa "^sleep 47" || true');
  try {
    await page.goto(URL_);
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
    check('workspace registered', (await api('POST', '/workspaces', { name: 'r4-ws' })).status === 201);
    await page.reload();
    await page.waitForSelector('select[aria-label=Workspace]');
    await page.selectOption('select[aria-label=Workspace]', { label: 'r4-ws' });
    await sleep(600);
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    await page.fill('textarea[aria-label="Instruksi pekerjaan"]', 'Create R4_ONE.txt containing exactly R4_ONE_OK. Do not modify any other file.');
    await page.getByRole('button', { name: 'Mulai sesi' }).click();
    let list = []; for (let i = 0; i < 60 && !list.length; i++) { list = (await api('GET', '/sessions')).body.sessions; await sleep(500); }
    const sid = list[0].id;
    const d1 = await until(sid, (d) => d.attempts[0]?.terminal), a1 = d1.attempts[0];
    check('normal flow completed with a proven end', a1.phase === 'COMPLETED' && a1.report?.subtree_verified === true, `phase=${a1.phase} report=${brief(a1.report)}`);
    check('instruction carried out', dx('cat', WS + '/R4_ONE.txt') === 'R4_ONE_OK');
    check('no runtime process left', dx('sh', '-c', 'pgrep -fc "[o]pencode serve" || true') === '0');

    await say('Use the shell tool to run exactly this command and nothing else: sleep 47');
    let d2 = await until(sid, (d) => d.attempts.length === 2 && (d.attempts[1].terminal || sleepers() !== ''));
    check('follow-up on the same native session, real tool running', sleepers() !== '' && d2.native_session_id === d1.native_session_id, sleepers());
    info('processes', dx('sh', '-c', 'ps -eo pid,ppid,sid,args | grep -E "[o]pencode serve|sleep 4[7]" | cut -c1-90').replace(/\n/g, ' | '));
    await page.getByRole('button', { name: 'Stop', exact: true }).first().click();
    d2 = await until(sid, (d) => d.attempts[1].phase === 'CANCELLED' || d.attempts[1].phase === 'CANCEL_UNVERIFIED', 60000);
    let a2 = d2.attempts[1]; const alive = sleepers();
    info('after Stop', `phase=${a2.phase} stop_verified=${a2.stop_verified} tool=${alive || 'gone'} report=${brief(a2.report)}`);
    check('Stop is claimed as verified only when the tool is gone', a2.phase === 'CANCELLED' ? alive === '' : a2.stop_verified === false && a2.blocks_new_execution === true);
    await sleep(1500);
    const text = await page.locator('body').innerText();
    check('browser says the same as the registry', a2.phase === 'CANCELLED' ? text.includes('memverifikasi proses bersih') : text.includes('belum terverifikasi berhenti'));
    if (a2.phase !== 'CANCELLED') {
      const f = await api('POST', `/sessions/${sid}/messages`, { prompt: 'Create NO.txt containing exactly NO.', client_request_id: 'smoke-' + Date.now() });
      check('follow-up refused while unverified', f.status === 409, `${f.status} ${f.body?.error_code}`);
      for (let i = 0; i < 120 && sleepers(); i++) await sleep(500);
      const c = await api('POST', `/sessions/${sid}/cancel`);
      d2 = await get(sid); a2 = d2.attempts[1];
      check('repeated Stop settles once the tool has ended', a2.phase === 'CANCELLED', `http=${c.status} phase=${a2.phase} report=${brief(a2.report)}`);
    }
    await page.reload();
    await page.waitForSelector('select[aria-label=Workspace]');
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    await sleep(2000);
    await say('Create R4_TWO.txt containing exactly R4_TWO_OK. Do not modify any other file.');
    const d3 = await until(sid, (d) => d.attempts.length === 3 && d.attempts[2].terminal), a3 = d3.attempts[2];
    check('work continues after a proven stop', a3.phase === 'COMPLETED' && dx('cat', WS + '/R4_TWO.txt') === 'R4_TWO_OK', `phase=${a3.phase} report=${brief(a3.report)}`);
    check('three instructions, three spawns', dx('cat', '/work/state/spawn-count.txt') === '3', dx('cat', '/work/state/spawn-count.txt'));
  } catch (e) { check('script', false, String(e).slice(0, 600)); }
  await page.screenshot({ path: __dirname + '/last.png' });
  await b.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
