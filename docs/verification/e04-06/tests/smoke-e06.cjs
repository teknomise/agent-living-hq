// AHQ-E04.06: limited smoke test. Real Chrome -> UI build -> Control Plane -> Executor -> REAL OpenCode
// (empty HOME, free route). Create, approve twice, reject after approve, follow-up, two Stops, history.
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const C = 'ahq-e06-smoke', WS = '/work/ws/e06-ws';
const dx = (...a) => execFileSync('docker', ['exec', C, ...a], { encoding: 'utf8' }).trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
(async () => {
  const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const page = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
  const errors = []; page.on('pageerror', (e) => errors.push(String(e)));
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    return { status: r.status, body: await r.json().catch(() => null) };
  }, [m, p, body]);
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const history = async (sid) => (await api('GET', `/sessions/${sid}/commands`)).body.commands;
  const answered = {};
  // Click in the UI and send the same command from elsewhere, in one tick.
  const clickAnd = async (button, path, body) => {
    await button.waitFor({ timeout: 20000 });
    return button.evaluate(async (el, [path, body]) => {
      el.click();
      const r = await fetch('/api' + path, { method: 'POST', credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: JSON.stringify(body) });
      return { status: r.status, body: await r.json().catch(() => null) };
    }, [path, body]);
  };
  const until = async (sid, done, ms = 180000) => {
    for (const t0 = Date.now(); Date.now() - t0 < ms;) {
      const d = await get(sid);
      if (await done(d)) return d;
      const p = (d.pending_permissions || [])[0];
      if (p && !answered[p.id]) {
        answered[p.id] = p.attempt_id;
        const path = `/sessions/${sid}/permissions/${p.id}/reply`;
        // The click of the user and, at the same moment, the same decision from elsewhere.
        const button = page.locator(`[data-request-id="${p.id}"]`).getByRole('button', { name: 'Izinkan sekali' });
        const twin = await clickAnd(button, path, { decision: 'once', attempt_id: p.attempt_id });
        const again = await api('POST', path, { decision: 'once' });
        const other = await api('POST', path, { decision: 'reject' });
        check('same decision again: same result; other decision refused', twin.status === 200 && again.status === 200 && other.body.error_code === 'PERMISSION_ALREADY_DECIDED', `${p.action} ${twin.status} ${again.status} ${other.status}`);
      }
      await sleep(400);
    }
    throw new Error('timeout ' + JSON.stringify((await get(sid)).attempts.map((a) => [a.phase, a.note])));
  };
  const say = async (t) => { const box = page.locator('textarea:visible').last(); await box.fill(t); await box.press('Enter'); };
  const sleepers = () => dx('sh', '-c', 'pgrep -fa "^sleep 47" || true');
  const spawns = () => dx('cat', '/work/state/spawn-count.txt');
  try {
    await page.goto('http://127.0.0.1:3917/');
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
    check('workspace registered', (await api('POST', '/workspaces', { name: 'e06-ws' })).status === 201);
    await page.reload();
    await page.waitForSelector('select[aria-label=Workspace]');
    await page.selectOption('select[aria-label=Workspace]', { label: 'e06-ws' });
    await sleep(600);
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    await page.fill('textarea[aria-label="Instruksi pekerjaan"]', 'Create E06_ONE.txt containing exactly E06_ONE_OK. Do not modify any other file.');
    await page.getByRole('button', { name: 'Mulai sesi' }).click();
    let list = []; for (let i = 0; i < 60 && !list.length; i++) { list = (await api('GET', '/sessions')).body.sessions; await sleep(500); }
    const sid = list[0].id;
    const d1 = await until(sid, (d) => d.attempts[0]?.terminal);
    check('first instruction completed', d1.attempts[0].phase === 'COMPLETED' && dx('cat', WS + '/E06_ONE.txt') === 'E06_ONE_OK', d1.attempts[0].phase);
    await say('Use the shell tool to run exactly this command and nothing else: sleep 47');
    let d2 = await until(sid, (d) => d.attempts.length === 2 && (d.attempts[1].terminal || sleepers() !== ''));
    check('follow-up on the same native session, real tool running', sleepers() !== '' && d2.native_session_id === d1.native_session_id);
    const msg = (await history(sid)).find((c) => c.type === 'session.message');
    const replay = await api('POST', `/sessions/${sid}/messages`, { prompt: 'Use the shell tool to run exactly this command and nothing else: sleep 47', client_request_id: msg.request_id });
    check('repeated follow-up is a replay', replay.status === 200 && spawns() === '2', `${replay.status} spawns=${spawns()}`);
    const stop = await clickAnd(page.getByRole('button', { name: 'Stop', exact: true }).first(), `/sessions/${sid}/cancel`, { client_request_id: 'smoke-second-stop' });
    d2 = await until(sid, (d) => ['CANCELLED', 'CANCEL_UNVERIFIED'].includes(d.attempts[1].phase), 60000);
    await sleep(1500);
    const stops = (await history(sid)).filter((c) => c.type === 'session.stop');
    check('two simultaneous Stops are one command', stop.status === 200 && stops.length === 1 && stops[0].final, `http=${stop.status} phase=${d2.attempts[1].phase} stop=${stops.map((c) => c.state)}`);
    check('tool gone after a verified stop', d2.attempts[1].phase === 'CANCELLED' && sleepers() === '');
    const late = await api('POST', `/sessions/${sid}/cancel`, {});
    check('Stop after the end does nothing', late.status === 409 && late.body.error_code === 'NOT_RUNNING', `${late.status}`);
    const [rid, attempt] = Object.entries(answered)[0] || [];
    if (rid) {
      await say('Create E06_TWO.txt containing exactly E06_TWO_OK. Do not modify any other file.');
      const old = await api('POST', `/sessions/${sid}/permissions/${rid}/reply`, { decision: 'once', attempt_id: attempt });
      check('old decision is not applied to the new attempt', old.body.error_code === 'STALE_COMMAND', `${old.status} ${old.body.error_code}`);
      const d3 = await until(sid, (d) => d.attempts.length === 3 && d.attempts[2].terminal);
      check('work continues', d3.attempts[2].phase === 'COMPLETED' && dx('cat', WS + '/E06_TWO.txt') === 'E06_TWO_OK', d3.attempts[2].phase);
    } else check('a permission was asked', false);
    const h = await history(sid);
    console.log('HISTORY ' + h.map((c) => `${c.type}${c.decision ? '(' + c.decision + ')' : ''}=${c.state}/sent ${c.send_count}`).join(', '));
    check('every command final and sent once', h.every((c) => c.final && c.send_count === 1));
    check('one decision per request', new Set(h.filter((c) => c.target).map((c) => c.target)).size === h.filter((c) => c.target).length);
    check('spawns equal instructions', spawns() === '3', spawns());
    check('no instruction text in the ledger', !JSON.stringify(h).includes('E06_ONE'));
    check('no page errors', errors.length === 0, errors.join(' | '));
  } catch (e) { check('script', false, String(e).slice(0, 600)); }
  await b.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
