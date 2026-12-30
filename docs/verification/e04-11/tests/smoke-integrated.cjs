// AHQ-E04.11 walkthrough: real Chrome -> UI build -> Control Plane -> Executor -> REAL
// OpenCode (empty HOME, built-in free route), one disposable workspace.
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const C = 'ahq-e11-smoke', OUT = process.env.SP + '/smoke/shots';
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
  const cont = async (sid) => (await api('GET', `/sessions/${sid}/continuity`)).body;
  const attention = async () => (await api('GET', '/attention')).body;
  const until = async (what, fn, ms = 180000) => {
    for (const t0 = Date.now(); Date.now() - t0 < ms;) {
      const v = await fn().catch(() => null);
      if (v) return v;
      await sleep(700);
    }
    throw new Error('timeout ' + what);
  };
  const shot = (n) => page.screenshot({ path: `${OUT}/${n}.png` });
  const panel = () => page.getByLabel('Kontinuitas sesi');
  const show = async (sid, n) => {
    await page.getByRole('tab', { name: /Communication/ }).first().click(); await sleep(600);
    await page.locator('aside').getByText('Session ' + sid.slice(0, 8), { exact: false }).first().click(); await sleep(6000);
    await panel().scrollIntoViewIfNeeded(); await shot(n);
  };
  const signIn = async () => {
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
  };
  const reload = async () => { await page.reload(); await page.waitForSelector('select[aria-label=Workspace]'); await sleep(3500); };
  const approve = () => page.getByRole('button', { name: 'Izinkan sekali' }).click();
  const tool = (c) => `Use the shell tool to run exactly this command and nothing else: ${c}`;
  const openItem = (sid) => attention().then((a) => a.items.find((i) => i.session_id === sid && i.kind === 'permission' && i.state === 'OPEN'));
  const spawns = () => Number(sh('cat /work/state/spawn-count.txt'));
  try {
    await page.goto('http://127.0.0.1:3919/');
    await signIn();
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await reload();
    check('1 Agent HQ opened and signed in', true);
    await page.selectOption('select[aria-label=Workspace]', w); await sleep(700);
    const start = async (prompt) => {
      const known = (await sessions()).length;
      await page.getByRole('button', { name: 'Sesi baru', exact: true }).click();
      await page.fill('textarea[aria-label="Instruksi pekerjaan"]', prompt);
      await page.getByRole('button', { name: 'Mulai sesi' }).click();
      return until('new session', async () => { const all = await sessions(); return all.length === known + 1 && all.map((s) => s.id).find((id) => !ids.includes(id)); });
    };
    const ids = [];
    // Acceptance: calc.add(2, 3) == 5, and result.txt says CHECK_OK only if that held.
    const work = tool(`printf 'def add(a, b):\\n    return a + b\\n' > calc.py && python3 -c 'import calc; assert calc.add(2, 3) == 5' && echo CHECK_OK > result.txt`);
    ids.push(await start(work));
    check('2-3 a first session with a technical task', Boolean(ids[0]));
    await until('asks', () => openItem(ids[0]));
    ids.push(await start(tool('echo TWO > two.txt')));
    ids.push(await start(tool('echo THREE > three.txt')));
    const [one, two, three] = ids;
    await until('queued', async () => (await get(two)).status === 'queued' && (await get(three)).status === 'queued');
    check('4-5 two more sessions wait in line', spawns() === 1, J([(await get(two)).queue.position, (await get(three)).queue.position]));
    await show(two, '01-queue');
    await show(one, '02-asking');
    check('6 a permission request waits', (await attention()).counts.active === 1);
    await reload(); await show(one, '03-after-reload');
    check('8 after a browser reload request and queue are there', (await openItem(one)) && (await get(three)).status === 'queued');
    sh("kill $(pgrep -f '^/bin2/agent-hq-server'); sleep 1; true");
    execFileSync('docker', ['exec', '-d', C, 'bash', '/work/cp.sh']);
    await until('control plane back', async () => (await api('GET', '/healthz')).status === 200);
    await until('item again', () => openItem(one), 60000);
    await reload(); await show(one, '04-after-restart');
    check('9-10 after a Control Plane restart it goes on', (await attention()).counts.active === 1 && (await get(two)).status === 'queued' && spawns() === 1);
    const cp = await cont(one);
    check('11 the checkpoint names task, native session and the request', cp.checkpoint.context.objective === work && Boolean(cp.checkpoint.native_session_id) && cp.checkpoint.context.pending_attention.length === 1, J([cp.checkpoint.revision, cp.checkpoint.reason]));
    await show(three, '05-before-cancel');
    await page.getByRole('button', { name: 'Batalkan antrean' }).first().click();
    await until('cancelled', async () => (await get(three)).status === 'cancelled');
    await show(three, '06-cancelled');
    check('12 one waiting instruction cancelled', (await get(two)).status === 'queued');
    await show(one, '07-answer'); await approve();
    await until('first done', async () => (await get(one)).status === 'completed');
    check('7,13 answered in the browser, the first job done', sh('cat /work/ws/e07-ws/result.txt') === 'CHECK_OK' && sh("cd /work/ws/e07-ws && python3 -c 'import calc; print(calc.add(40, 2))'") === '42');
    await until('the second starts by itself', () => openItem(two));
    await show(two, '08-second-started');
    check('14 the next session started by itself', spawns() === 2);
    await approve();
    await until('second done', async () => (await get(two)).status === 'completed');
    check('14b its result', sh('cat /work/ws/e07-ws/two.txt') === 'TWO');
    const native = (await get(one)).native_session_id;
    await show(one, '09-first-completed');
    const box = page.locator(`textarea[placeholder^="Message "]`).first();
    await box.fill(tool('echo MORE >> result.txt')); await page.getByRole('button', { name: 'Send' }).click();
    await until('asks again', () => openItem(one)); await show(one, '10-follow-up'); await approve();
    await until('follow-up done', async () => (await get(one)).status === 'completed');
    const end = await get(one);
    check('15 the follow-up stays on the same native session', end.native_session_id === native && end.attempts.length === 2);
    const cmds = (await api('GET', `/sessions/${one}/commands`)).body.commands;
    check('16 results and the command history', sh('cat /work/ws/e07-ws/result.txt') === 'CHECK_OK\nMORE' && cmds.every((c) => c.state === 'COMPLETED') && cmds.length >= 3 && spawns() === 3, J(cmds.map((c) => [c.type, c.state])));
    await show(one, '11-history');
    const provider = (await cont(one)).provider;
    check('16b the provider is shown as observed', provider[0].status === 'available' && provider[0].remaining === 'unsupported', J([provider[0].model, provider[0].status]));
    await until('nothing left', async () => (await attention()).counts.active === 0, 30000);
    const caps = (await api('GET', '/resources')).body;
    const free = caps.slots.held === 0 && caps.slots.unresolved === 0 && Object.values(caps.reserved).every((v) => v === 0) && caps.queue.waiting === 0;
    const views = await Promise.all(ids.map(get));
    check('17 nothing is reserved or held afterwards', free && views.every((v) => ['completed', 'cancelled'].includes(v.status) && !v.identity.new_execution_blocked && (!v.workspace_reservation || v.workspace_reservation.state !== 'held')), J([views.map((v) => v.status), caps.slots, caps.reserved, caps.queue]));
    await show(one, '12-finished');
    check('no page errors', errors.length === 0, errors.join(' | '));
  } catch (e) { check('script', false, String(e).slice(0, 900)); await shot('99-trouble'); }
  await b.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
