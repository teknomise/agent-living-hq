// AHQ-E04.07 walkthrough: real Chrome -> UI build -> Control Plane -> Executor -> REAL OpenCode (empty
// HOME, free route). Permission requests come from the runtime; decisions are made with the buttons.
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const C = 'ahq-e07-smoke', OUT = process.env.SP + '/smoke/shots';
require('fs').mkdirSync(OUT, { recursive: true });
const sh = (cmd) => execFileSync('docker', ['exec', C, 'sh', '-c', cmd], { encoding: 'utf8' }).trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const J = JSON.stringify;
(async () => {
  const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const page = await (await b.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 })).newPage();
  const errors = []; page.on('pageerror', (e) => errors.push(String(e)));
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    return { status: r.status, body: await r.json().catch(() => null) };
  }, [m, p, body]);
  const sessions = async () => (await api('GET', '/sessions')).body.sessions;
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const attention = async () => (await api('GET', '/attention')).body;
  const until = async (what, fn, ms = 180000) => {
    for (const t0 = Date.now(); Date.now() - t0 < ms;) {
      const v = await fn().catch(() => null);
      if (v) return v;
      await sleep(500);
    }
    throw new Error('timeout ' + what);
  };
  const shot = (n) => page.screenshot({ path: `${OUT}/${n}.png` });
  const text = () => page.locator('body').innerText();
  const comm = async () => { await page.getByRole('tab', { name: /Communication/ }).first().click(); await sleep(800); };
  const open = async (sid) => { await comm(); await page.locator('aside').getByText('Session ' + sid.slice(0, 8), { exact: false }).first().click(); await sleep(2000); };
  const compose = async (wid, prompt) => {
    await page.selectOption('select[aria-label=Workspace]', wid); await sleep(700);
    await page.getByRole('button', { name: 'Sesi baru', exact: true }).click();
    await page.fill('textarea[aria-label="Instruksi pekerjaan"]', prompt);
    await page.getByRole('button', { name: 'Mulai sesi' }).click();
  };
  const start = async (wid, prompt) => {
    const before = new Set((await sessions()).map((s) => s.id));
    await compose(wid, prompt);
    return until('session made', async () => (await sessions()).find((s) => !before.has(s.id))?.id);
  };
  const tool = (c) => `Use the shell tool to run exactly this command and nothing else: ${c}`;
  const itemOf = async (sid, state) => (await attention()).items.find((i) => i.session_id === sid && i.kind === 'permission' && (!state || i.state === state));
  const replies = async (sid) => (await api('GET', `/sessions/${sid}/commands`)).body.commands.filter((c) => c.type === 'session.permission');
  const signIn = async () => {
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
  };
  const reload = async () => { await page.reload(); await page.waitForSelector('select[aria-label=Workspace]'); await sleep(3500); };
  try {
    await page.goto('http://127.0.0.1:3917/');
    await signIn();
    const w1 = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await reload();

    // --- approve -------------------------------------------------------------
    const a = await start(w1, tool('echo PERM_OK > p.txt'));
    const item = await until('permission item', () => itemOf(a, 'OPEN'));
    await open(a);
    let t = await text();
    check('1  a native permission request is one item', (await attention()).counts.active === 1 && item.source === 'runtime' && !!item.native_request_id, J([item.reason, item.detail]));
    check('2  page shows it: count, card and decisions', /Needs you\s*1/i.test(t) && await page.getByRole('button', { name: 'Izinkan sekali' }).isVisible());
    await shot('01-permission-open');
    await reload(); await open(a);
    const again = await itemOf(a);
    check('3  after a browser reload it is the same single item', again.id === item.id && (await attention()).counts.active === 1 && await page.getByRole('button', { name: 'Izinkan sekali' }).isVisible());
    await shot('02-after-reload');

    sh("kill $(pgrep -f '^/bin2/agent-hq-server') ; sleep 1; true");
    execFileSync('docker', ['exec', '-d', C, 'bash', '/work/cp.sh']);
    await until('control plane back', async () => (await api('GET', '/healthz')).status === 200);
    const back = await until('confirmed again', () => itemOf(a, 'OPEN'), 60000);
    await reload(); await open(a);
    check('4  after a Control Plane restart it is there and confirmed', back.id === item.id && back.native_request_id === item.native_request_id && (await attention()).items.filter((i) => i.session_id === a).length === 1);
    await shot('03-after-cp-restart');

    await page.getByRole('button', { name: 'Izinkan sekali' }).dblclick();
    const done = await until('resolved', () => itemOf(a, 'RESOLVED'));
    await until('completed', async () => (await get(a)).status === 'completed');
    const sent = await replies(a);
    check('5  the runtime got the decision exactly once', sent.length === 1 && sent[0].state === 'COMPLETED' && sent[0].send_count === 1 && sh('cat /work/ws/e07-ws/p.txt') === 'PERM_OK', J(sent.map((c) => [c.state, c.send_count])));
    check('6  closed with proof', done.decision === 'once' && done.evidence.command_id === sent[0].command_id && done.resolved_by === 'owner', J(done.evidence));
    check('7  nothing pending any more', (await attention()).counts.active === 0);
    await sleep(3500);
    await page.getByRole('button', { name: /Needs you/i }).first().click(); await sleep(800);
    await page.getByRole('button', { name: /^History [0-9]/ }).click(); await sleep(800);
    await shot('04-history'); await page.keyboard.press('Escape');
    await page.getByLabel('Close Attention Center').click().catch(() => {});

    // --- reject --------------------------------------------------------------
    const r = await start(w1, tool('echo NO > n.txt'));
    await until('second item', () => itemOf(r, 'OPEN'));
    await open(r);
    await page.getByRole('button', { name: 'Tolak', exact: true }).click();
    const no = await until('rejected', () => itemOf(r, 'REJECTED'));
    await until('ended', async () => ['failed', 'completed'].includes((await get(r)).status));
    await sleep(2000);
    const after = await attention();
    check('8  a rejection reaches the runtime once and closes the item', no.decision === 'reject' && (await replies(r)).length === 1 && sh('test -e /work/ws/e07-ws/n.txt && echo there || echo absent') === 'absent', J([no.evidence, (await get(r)).status]));
    check('9  and leaves nothing pending', after.counts.active === 0, J(after.counts));
    await shot('05-rejected');

    // --- E0403-R2: the answer is lost ----------------------------------------
    const say = 'Reply with the single word OK and do nothing else.';
    const count = async () => (await sessions()).length;
    let n = await count();
    // Arrived at the server, the answer did not.
    await page.route('**/api/sessions', async (route) => {
      if (route.request().method() !== 'POST') return route.continue();
      await route.fetch(); await route.abort();
    });
    await compose(w1, say); await sleep(2500);
    await page.unroute('**/api/sessions');
    await reload();
    check('10 lost answer, reload: the request is found, one session, nothing to resend', (await count()) === n + 1 && (await page.getByText('Kirim ulang').count()) === 0, `${n} -> ${await count()}`);
    // Never arrived.
    n = await count();
    await page.route('**/api/sessions', (route) => (route.request().method() === 'POST' ? route.abort() : route.continue()));
    await compose(w1, say); await sleep(2000);
    await page.unroute('**/api/sessions');
    await reload();
    check('11 never arrived: still listed after a reload, no session', (await count()) === n && await page.getByRole('button', { name: /Kirim ulang/ }).isVisible());
    await shot('06-unanswered');
    await page.getByRole('button', { name: /Kirim ulang/ }).click(); await sleep(3500);
    check('12 sent again: exactly one session, banner gone', (await count()) === n + 1 && (await page.getByText('Kirim ulang').count()) === 0);
    n = await count();
    await start(w1, say);
    check('13 the same words on purpose are a new session', (await count()) === n + 1);
    check('no page errors', errors.length === 0, errors.join(' | '));
  } catch (e) { check('script', false, String(e).slice(0, 900)); await shot('99-trouble'); }
  await b.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
