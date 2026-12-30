// AHQ-E04.08 / E04.09 walkthrough: real Chrome -> UI build -> Control Plane -> Executor -> REAL
// OpenCode (empty HOME, built-in free route), one disposable workspace.
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const C = 'ahq-e09-smoke', OUT = process.env.SP + '/smoke/shots';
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
    await page.selectOption('select[aria-label=Workspace]', w); await sleep(700);
    await page.getByRole('button', { name: 'Sesi baru', exact: true }).click();
    await page.fill('textarea[aria-label="Instruksi pekerjaan"]', tool('echo CKPT_OK > c.txt'));
    await page.getByRole('button', { name: 'Mulai sesi' }).click();
    const sid = await until('session', async () => (await sessions())[0]?.id);
    const first = await until('first checkpoint', async () => (await cont(sid)).checkpoint);
    check('1-2 a technical task, a first checkpoint', first.revision >= 1 && first.context.objective.includes('CKPT_OK'), J([first.revision, first.reason]));
    await until('asks', () => openItem(sid));
    const asked = await until('checkpoint of the request', async () => { const v = await cont(sid); return v.checkpoint.reason === 'attention_requested' && v; });
    check('3 it waits for permission, written down', asked.checkpoint.context.pending_attention.length === 1 && asked.continuity.mode === 'reconnect', J([asked.checkpoint.revision, asked.continuity.mode]));
    await reload(); await show(sid, '01-asking');
    check('4 after a browser reload the panel shows it', /Menunggu manusia/.test(await panel().innerText()));
    sh("kill $(pgrep -f '^/bin2/agent-hq-server'); sleep 1; true");
    execFileSync('docker', ['exec', '-d', C, 'bash', '/work/cp.sh']);
    await until('control plane back', async () => (await api('GET', '/healthz')).status === 200);
    await until('item again', () => openItem(sid), 60000);
    const back = await cont(sid);
    check('5-6 after a Control Plane restart identity and context are back', back.attempt_id === asked.attempt_id && back.checkpoint.native_session_id === asked.checkpoint.native_session_id && back.checkpoint.context.objective === asked.checkpoint.context.objective && back.checkpoint.revision >= asked.checkpoint.revision, J([back.checkpoint.revision, back.checkpoint.reason]));
    check('7 one request pending, as before', (await attention()).counts.active === 1);
    await reload(); await show(sid, '02-after-restart');
    await approve();
    await until('completed', async () => (await get(sid)).status === 'completed');
    const done = await until('completion checkpoint', async () => { const v = await cont(sid); return v.checkpoint.reason === 'instruction_completed' && v; });
    check('8-10 decided, finished, result and checkpoint agree', sh('cat /work/ws/e07-ws/c.txt') === 'CKPT_OK' && done.checkpoint.context.done[0].changed_files.includes('c.txt') && done.workspace.status === 'unchanged' && done.continuity.mode === 'follow_up_native', J([done.workspace.status, done.continuity.mode]));
    await show(sid, '03-completed');

    sh('echo mine > /work/ws/e07-ws/mine.txt');
    const outside = await cont(sid);
    await show(sid, '04-outside-change');
    check('10b a change by hand is named', outside.workspace.status === 'external' && /di luar pekerjaan agen/.test(await panel().innerText()), J(outside.workspace.changes));
    await page.getByRole('button', { name: 'Tandai sudah diperiksa' }).click(); await sleep(3000);
    check('10c reviewed, file untouched', (await cont(sid)).workspace.status === 'unchanged' && sh('cat /work/ws/e07-ws/mine.txt') === 'mine');

    const native = (await get(sid)).native_session_id;
    const box = page.locator(`textarea[placeholder^="Message "]`).first();
    await box.fill(tool('echo MORE >> c.txt')); await page.getByRole('button', { name: 'Send' }).click();
    await until('asks again', () => openItem(sid)); await show(sid, '05-follow-up'); await approve();
    await until('completed', async () => (await get(sid)).status === 'completed');
    const two = await get(sid);
    check('11 the follow-up stays on the same native session', two.native_session_id === native && two.attempts.length === 2 && sh('cat /work/ws/e07-ws/c.txt') === 'CKPT_OK\nMORE');
    check('12 one execution per instruction', spawns() === 2, 'spawns=' + spawns());

    await box.fill(tool('setsid sleep 250 >/dev/null 2>&1 & sleep 240')); await page.getByRole('button', { name: 'Send' }).click();
    await until('asks to sleep', () => openItem(sid)); await show(sid, '06-before-trouble'); await approve();
    await until('sleep runs', async () => sh("pgrep -f '^sleep 240|sleep 240' | head -1"));
    sh("kill -9 $(pgrep -f '^/bin2/agent-hq-executor')");
    await until('unreachable', async () => (await cont(sid)).conditions.some((c) => c.code === 'EXECUTOR_UNREACHABLE'), 60000);
    await show(sid, '07-executor-gone');
    check('13a executor gone: not shown as finished, only another look', !['completed', 'failed'].includes((await get(sid)).status) && J((await cont(sid)).actions) === J(['check_again']));
    execFileSync('docker', ['exec', '-d', C, 'bash', '/work/ex.sh']);
    let lastView = null;
    const replaced = await until('replaced', async () => { const v = lastView = await cont(sid); return v.conditions.some((c) => c.code === 'LEFTOVER_PROCESSES') && v.conditions.some((c) => c.code === 'WORKSPACE_HELD') && v; }, 40000).catch((e) => {
      console.log('DBG view', J([lastView.phase, lastView.conditions.map((c) => c.code), lastView.actions]));
      console.log('DBG procs', sh("ps -eo pid,ppid,sid,etimes,cmd | grep -E 'sleep|opencode|executor' | grep -v grep || true"));
      console.log('DBG ledger', sh("tail -c 1500 /work/state/ledger.jsonl"));
      throw e;
    });
    await show(sid, '08-replaced');
    check('13b replaced executor: leftovers named, workspace held, nothing restarted', replaced.actions.includes('stop_leftovers') && !replaced.actions.includes('start_from_checkpoint') && replaced.conditions.some((c) => c.code === 'WORKSPACE_HELD'), J([replaced.phase, replaced.conditions.map((c) => c.code), replaced.actions]));
    await page.getByRole('button', { name: 'Periksa lagi' }).click(); await sleep(3000);
    await page.getByRole('button', { name: 'Hentikan proses sisa' }).click(); await sleep(6000);
    const after = await cont(sid);
    await show(sid, '09-after-stop');
    const left = sh("pgrep -f '[o]pencode serve' | wc -l; pgrep -f '^sleep 2[45]0' | wc -l").replace(/\n/g, ' ');
    check('14 leftovers ended from the page, outcome still unknown', left === '0 0' && after.phase === 'UNKNOWN' && !after.conditions.some((c) => c.code === 'LEFTOVER_PROCESSES') && after.audit[0].action === 'stop_leftovers', J([left, after.phase, after.conditions.map((c) => c.code)]));
    check('no page errors', errors.length === 0, errors.join(' | '));
  } catch (e) { check('script', false, String(e).slice(0, 900)); await shot('99-trouble'); }
  await b.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
