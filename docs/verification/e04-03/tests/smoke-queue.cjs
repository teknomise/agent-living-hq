// AHQ-E04.03 + E04.04, walkthrough of the work order: real Chrome -> UI build -> Control Plane -> Executor
// -> REAL OpenCode (empty HOME, free route, one at a time). Sessions are made and cancelled in the UI.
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
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  // Real processes, counted from outside all the while: never two runtimes.
  let most = 0, watching = true;
  const natives = () => sh("pgrep -fc '^/bin2/opencode serve' || true").split('\n')[0];
  const watch = (async () => { while (watching) { most = Math.max(most, Number(natives())); await sleep(400); } })();
  const spawns = () => Number(sh('cat /work/state/spawn-count.txt 2>/dev/null || echo 0'));
  const until = async (what, sid, done, ms = 150000) => {
    let d;
    for (const t0 = Date.now(); Date.now() - t0 < ms;) {
      d = await get(sid);
      if (await done(d)) return d;
      const p = (d.pending_permissions || [])[0];
      if (p) await api('POST', `/sessions/${sid}/permissions/${p.id}/reply`, { decision: 'once', attempt_id: p.attempt_id });
      await sleep(300);
    }
    throw new Error(`timeout ${what}: ${J(d && [d.status, d.queue, d.lifecycle])}`);
  };
  const shot = (n) => page.screenshot({ path: `${OUT}/${n}.png` });
  const text = () => page.locator('body').innerText();
  const comm = () => page.getByRole('tab', { name: /Communication/ }).first().click();
  // A new session, by hand.
  const start = async (wid, prompt) => {
    const before = new Set((await api('GET', '/sessions')).body.sessions.map((s) => s.id));
    await page.selectOption('select[aria-label=Workspace]', wid); await sleep(700);
    await page.getByRole('button', { name: 'Sesi baru', exact: true }).click();
    await page.fill('textarea[aria-label="Instruksi pekerjaan"]', prompt);
    const answer = page.waitForResponse((r) => r.request().method() === 'POST' && r.url().endsWith('/api/sessions'));
    await page.getByRole('button', { name: 'Mulai sesi' }).click();
    const status = (await answer).status(); await sleep(1500);
    const made = (await api('GET', '/sessions')).body.sessions.filter((s) => !before.has(s.id));
    return { status, made, sid: made[0]?.id };
  };
  const tool = (c) => `Use the shell tool to run exactly this command and nothing else: ${c}`;
  const open = async (sid) => { await page.locator('aside').getByText('Session ' + sid.slice(0, 8), { exact: false }).first().click(); await sleep(1500); };
  try {
    await page.goto('http://127.0.0.1:3917/');
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
    const w1 = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    const w2 = (await api('POST', '/workspaces', { name: 'e07-other' })).body.id;
    await page.reload(); await page.waitForSelector('select[aria-label=Workspace]'); await sleep(1500);

    const a = await start(w1, tool('sleep 45 && echo A_OK > a.txt'));
    await until('A at work', a.sid, () => sh("pgrep -f '^sleep 45' || true") !== '');
    check('1  A runs', a.status === 201 && spawns() === 1 && natives() === '1', J({ status: a.status, spawns: spawns() }));
    const b1 = await start(w2, tool('echo B_OK > b.txt'));
    const c1 = await start(w1, tool('sleep 6 && echo C_OK > c.txt'));
    const [qb, qc] = [(await get(b1.sid)).queue, (await get(c1.sid)).queue];
    check('2  B is taken in while A runs', b1.status === 202 && qb.state === 'WAITING' && qb.position === 1 && qb.reason === 'EXECUTION_SLOT_EXHAUSTED', J(qb));
    check('3  C, in the workspace of A, too', c1.status === 202 && qc.position === 2 && qc.reason === 'WORKSPACE_BUSY', J(qc));
    const idle = async (sid) => { const d = await get(sid); return d.status === 'queued' && d.lifecycle.runtime_liveness === 'not_started' && !d.attempts[0].executor_session_id && !d.workspace_reservation; };
    check('4  both wait, nothing was started for them', await idle(b1.sid) && await idle(c1.sid) && spawns() === 1 && natives() === '1');
    let t = await text();
    check('4b the page says so', /Waiting for workspace/i.test(t) && /Mengantre di posisi 2/.test(t) && await page.getByText('Batalkan antrean').isVisible(), (t.match(/Mengantre di posisi[^\n]*/) || [])[0]);
    await shot('01-c-waits-for-workspace');
    await page.reload(); await page.waitForSelector('select[aria-label=Workspace]'); await sleep(2500);
    await comm(); await sleep(1500);
    const list = (await api('GET', '/sessions')).body.sessions;
    check('5+6 after a reload the queue is still there', [b1, c1].every((x, i) => list.find((s) => s.id === x.sid)?.queue?.position === i + 1), J(list.map((s) => [s.status, s.queue?.position])));
    await open(b1.sid);
    t = await text();
    check('6b B on the page', /Waiting for execution slot/i.test(t) && /Mengantre di posisi 1/.test(t), (t.match(/Mengantre di posisi[^\n]*/) || [])[0]);
    await shot('02-b-waits-after-reload');
    await page.getByText('Batalkan antrean').click(); await sleep(2500);
    const db = await get(b1.sid), qc2 = (await get(c1.sid)).queue;
    check('7  B is cancelled in the queue', db.status === 'cancelled' && db.queue.state === 'CANCELLED' && qc2.position === 1 && spawns() === 1, J([db.queue.state, db.lifecycle.runtime_state, qc2.position]));
    await shot('03-b-cancelled');
    const da = await until('A ends', a.sid, (d) => d.status === 'completed');
    check('8  A ends, proven', da.lifecycle.termination.state === 'verified' && da.workspace_reservation.state === 'released' && sh('cat /work/ws/e07-ws/a.txt') === 'A_OK', J([da.lifecycle.termination.state, da.workspace_reservation]));
    await open(c1.sid);
    let seen = false;
    const run = await until('C at work', c1.sid, async (d) => { if (d.status === 'running' && !seen) { seen = true; await sleep(1200); await shot('04-c-runs-by-itself'); } return seen; }, 60000);
    const dc = await until('C ends', c1.sid, (d) => d.status === 'completed');
    check('9  C went by itself', seen && spawns() === 2 && dc.queue.state === 'DISPATCHED' && dc.workspace_reservation.generation > da.workspace_reservation.generation, J([dc.queue.state, dc.workspace_reservation]));
    const cmds = async (sid) => (await api('GET', `/sessions/${sid}/commands`)).body.commands.map((c) => [c.type, c.state, c.send_count]);
    const all = { a: await cmds(a.sid), b: await cmds(b1.sid), c: await cmds(c1.sid) };
    const once = (l) => l.filter((c) => c[0] === 'session.create').length === 1 && l.find((c) => c[0] === 'session.create')[2];
    const files = sh('cd /work/ws; cat e07-ws/c.txt; ls e07-other');
    const ids = [da, dc].map((d) => d.attempts[0].executor_session_id);
    const r = (await api('GET', '/resources')).body;
    check('10 identity, result, one start each', files === 'C_OK' && ids[0] !== ids[1] && da.id !== dc.id && once(all.a) === 1 && once(all.c) === 1 && once(all.b) === 0, J({ files, commands: all }));
    check('10b nothing is held any more', r.slots.held === 0 && r.reserved.memory_bytes === 0 && natives() === '0' && r.queue.waiting === 0, J({ slots: r.slots, queue: r.queue }));
    check('never two native runtimes', most === 1, `most at once: ${most}`);
    await sleep(2500); await shot('05-c-done');
    await page.getByRole('tab', { name: /Office/ }).first().click(); await sleep(2000); await shot('06-office');
    check('no page errors', errors.length === 0, errors.join(' | '));
  } catch (e) { check('script', false, String(e).slice(0, 900)); await shot('99-trouble'); }
  watching = false; await watch; await b.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
