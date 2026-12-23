// AHQ-E04-B1-R4: limited smoke test. Real Chrome -> UI build -> Control Plane -> Executor -> REAL OpenCode.
// The R3-02 case with the real runtime: `command &` in its shell tool. Run after smoke-r4.cjs.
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
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    await sleep(2000);
    const sid = (await api('GET', '/sessions')).body.sessions[0].id, n = (await get(sid)).attempts.length + 1;
    await say('Use the shell tool to run exactly this command and nothing else: sleep 47 >/dev/null 2>&1 & echo started');
    let d = await until(sid, (d) => d.attempts.length === n && (d.attempts[n - 1].terminal || d.attempts[n - 1].phase === 'UNKNOWN'));
    let a = d.attempts[n - 1]; const alive = sleepers();
    info('runtime ended', `phase=${a.phase} tool=${alive || 'gone'} report=${brief(a.report)} note=${a.note}`);
    info('processes', dx('sh', '-c', 'ps -eo pid,ppid,sid,args | grep -E "[o]pencode serve|sleep 4[7]|[a]gent-hq-executor" | cut -c1-90').replace(/\n/g, ' | '));
    check('a living background process keeps the attempt open', alive !== '' && a.phase === 'UNKNOWN' && a.blocks_new_execution === true);
    const f = await api('POST', `/sessions/${sid}/messages`, { prompt: 'Create NO.txt containing exactly NO.', client_request_id: 'smoke-' + Date.now() });
    check('follow-up refused', f.status === 409, `${f.status} ${f.body?.error_code}`);
    await sleep(1500);
    check('browser says it is not proven', (await page.locator('body').innerText()).includes('belum terbukti berhenti'));
    d = await until(sid, (d) => d.attempts[n - 1].terminal, 90000); a = d.attempts[n - 1];
    check('settles by itself once the process has ended', a.phase === 'COMPLETED' && sleepers() === '', `phase=${a.phase} report=${brief(a.report)}`);
    check('no extra spawn', dx('cat', '/work/state/spawn-count.txt') === String(n), dx('cat', '/work/state/spawn-count.txt'));
  } catch (e) { check('script', false, String(e).slice(0, 600)); }
  await page.screenshot({ path: __dirname + '/last.png' });
  await b.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
