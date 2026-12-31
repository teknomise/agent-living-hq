// E05 batch 3.2: T01-T18. Real Chrome -> built UI -> Control Plane -> Executor -> SurrealDB, with the
// deterministic runtime of the backend tests (run.sh fake dock.cjs). Disturbances are real ones: lost
// answers, a restarted Control Plane, a paused Executor, a second account, a second tab. What happened
// is counted on the server side (spawns, command ledger, runtime log, files, processes), not on screen.
const { open, sh, sleep } = require('../../e05-batch-02-1/tests/common.cjs');
const { execFileSync } = require('child_process');
const C = process.env.AHQ_C, OUT = process.env.SHOTS;
const J = JSON.stringify;
const WS = '/work/ws/e07-ws';
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const spawns = () => Number(sh('cat /work/state/spawn-count.txt 2>/dev/null || echo 0'));
const logged = (word) => Number(sh(`grep -c "^${word}" ${WS}/.fake-oc.log || true`));
const exists = (f) => sh(`test -e ${WS}/${f} && echo y || echo n`) === 'y';
const alive = (pid) => sh(`kill -0 ${pid} 2>/dev/null && echo y || echo n`) === 'y';
const pidOf = (f) => sh(`cat ${WS}/${f}`);

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready, context } = ui;
  const sent = [];
  context.on('request', (r) => { if (r.method() === 'POST' && r.url().includes('/api/sessions')) sent.push(new URL(r.url()).pathname); });
  const posts = (end, since = 0) => sent.slice(since).filter((p) => p.endsWith(end)).length;
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const commands = async (sid, type) => (await api('GET', `/sessions/${sid}/commands`)).body.commands.filter((c) => c.type === type);
  const status = (sid, want, ms = 40000) => until(`status ${want}`, async () => { const s = await get(sid); return s.status === want ? s : null; }, ms, 200);
  const shot = async (name, p = page) => { await sleep(400); await p.screenshot({ path: `${OUT}/${name}.png` }); };
  const dock = (p = page) => p.locator('[data-dock]').first();
  const state = (p = page) => dock(p).getAttribute('data-state');
  const inState = (kind, p = page, ms = 30000) => p.locator(`[data-dock][data-state="${kind}"]`).first().waitFor({ timeout: ms });
  const fact = (name, p = page) => dock(p).locator(`[data-fact="${name}"]`).innerText();
  const button = (name, p = page) => dock(p).getByRole('button', { name, exact: true });
  const box = (p = page) => p.getByRole('textbox', { name: 'Instruksi' });
  const conversation = (p = page) => p.locator('[data-conversation]').first().innerText();
  const tab = async (re, p = page) => { await p.getByRole('tab', { name: re }).first().click(); await sleep(500); };
  const select = async (sid, p = page) => { await p.locator(`[data-session-row="${sid}"]`).click(); await p.locator(`[data-session-row="${sid}"][aria-current=true]`).waitFor(); await sleep(300); };
  let w, n = 0;
  const make = async (prompt) => {
    const made = await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: `e0532-dock-${String(++n).padStart(4, '0')}` });
    if (!made.body?.id) throw new Error('create: ' + J(made.body));
    await page.locator(`[data-session-row="${made.body.id}"]`).waitFor({ timeout: 30000 });
    await select(made.body.id);
    return made.body.id;
  };
  const over = (sid, k) => until(`attempt ${k} over`, async () => { const s = await get(sid); return s.attempts.length === k && s.attempts[k - 1].terminal ? s : null; }, 60000, 200);
  const stopClean = async (sid) => { await api('POST', `/sessions/${sid}/cancel`, {}); await status(sid, 'cancelled'); };
  const scenario = async (name, fn) => {
    if (process.env.ONLY && !name.startsWith(process.env.ONLY)) return;
    console.log(`--- ${name}`);
    try { await fn(); } catch (e) {
      check(`${name}: finished`, false, String(e).split('\n')[0]);
      await shot(`fail-${name.split(' ')[0]}`).catch(() => {});
      sh('pkill -CONT -f "^/bin2/agent-hq-executor"; true');
      const listed = (await api('GET', '/sessions')).body?.sessions ?? [];
      for (const x of listed.filter((x) => !['completed', 'failed', 'cancelled'].includes(x.status))) await api('POST', `/sessions/${x.id}/cancel`, {}).catch(() => {});
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      await page.setViewportSize({ width: 1440, height: 900 });
      await page.reload(); await ready();
      await tab(/Comms/);
    }
  };

  try {
    await ui.signIn();
    w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    await tab(/Comms/);

    await scenario('T01 send an instruction', async () => {
      await page.getByRole('textbox', { name: 'Instruksi pekerjaan' }).fill('Create one.txt containing exactly ONE.');
      await page.getByRole('form', { name: 'Sesi baru' }).locator('button[type=submit]').click();
      const sid = await until('created', async () => (await api('GET', '/sessions')).body.sessions[0]?.id, 30000);
      await over(sid, 1);
      await inState('completed');
      check('T01 one execution, the file is there, no stop is offered', spawns() === 1 && sh(`cat ${WS}/one.txt`) === 'ONE' && (await button('Hentikan').count()) === 0, `spawns ${spawns()}`);
      await shot('t01-completed');
    });

    await scenario('T02 stop a working agent', async () => {
      const sid = await make('HOLD t02');
      await inState('running');
      const server = pidOf('fake-server.pid'), before = spawns();
      check('T02 running: connection, data and attention are told apart', (await fact('Eksekusi')) === 'Berjalan' && (await fact('Koneksi')) === 'Tersambung' && (await fact('Data')) === 'Terkini' && (await fact('Perhatian')) === 'Tidak ada');
      await shot('t02-running');
      await button('Hentikan').click();
      const s = await status(sid, 'cancelled');
      await inState('cancelled');
      check('T02 stopped: proven by the Executor, the process is gone, nothing new ran', s.attempts[0].phase === 'CANCELLED' && !alive(server) && spawns() === before, `${s.attempts[0].phase} pid ${server} alive=${alive(server)}`);
      check('T02 the conversation is still there', (await conversation()).includes('HOLD t02'));
      await shot('t02-stopped');
    });

    await scenario('T03 stop while a tool runs', async () => {
      const sid = await make('HOLD TOOL USE:shell:sleep 60 t03');
      await inState('running');
      await until('beats', async () => exists('tool.pid') && exists('heartbeat.log'), 20000);
      const tool = pidOf('tool.pid');
      const text = await conversation();
      // The panel of a tool that still works is open by itself.
      check('T03 the real name of the tool is shown', (await page.locator('[data-tool-status]').first().innerText()).includes('shell: sleep 60'), (await page.locator('[data-tool-status]').first().innerText()).replace(/\n/g, ' '));
      check('T03 the tool runs', alive(tool) && text.includes('berjalan'), `pid ${tool}`);
      await shot('t03-tool-running');
      await button('Hentikan').click();
      await status(sid, 'cancelled');
      const size = sh(`wc -l < ${WS}/heartbeat.log`); await sleep(1000);
      check('T03 the tool is ended with it and writes no more', !alive(tool) && sh(`wc -l < ${WS}/heartbeat.log`) === size, `pid ${tool}`);
    });

    await scenario('T04 allow once', async () => {
      const replies = logged('reply '), before = spawns();
      const sid = await make('ASK Create allow.txt containing exactly OK.');
      await inState('permission');
      check('T04 nothing is done before the answer', !exists('allow.txt') && (await fact('Perhatian')) === 'Menunggu izin Anda');
      await shot('t04-permission');
      await button('Izinkan sekali').dblclick();
      await over(sid, 1);
      await inState('completed');
      const decided = await commands(sid, 'session.permission');
      check('T04 the session view says which request the last decision was for', (await get(sid)).command?.target === decided[0]?.target && Boolean(decided[0]?.target), J((await get(sid)).command));
      check('T04 allowed once: one decision in the ledger and at the runtime, the file written', decided.length === 1 && logged('reply ') === replies + 1 && sh(`cat ${WS}/allow.txt`) === 'OK' && spawns() === before + 1, `ledger ${decided.length}, runtime ${logged('reply ') - replies}`);
    });

    await scenario('T05 refuse', async () => {
      const sid = await make('ASK Create deny.txt containing exactly NO.');
      await inState('permission');
      await button('Tolak').click();
      await over(sid, 1);
      await inState('failed');
      await until('told', async () => (await conversation()).includes('Izin ditolak'), 20000);
      const main = await page.locator('[data-conversation-pane]').innerText();
      check('T05 refused: nothing written, and it says "Izin ditolak"', !exists('deny.txt') && main.includes('Izin ditolak'));
      // The server raises no failure to look into for what the user turned down.
      check('T05 the failure is said once, and nothing repeats it below', main.split('Izin ditolak').length === 2 && (await dock().locator('[data-attention-id]').count()) === 0 && (await box().count()) === 1, J((await dock().innerText()).replace(/\n/g, ' ')));
      await shot('t05-refused');
    });

    await scenario('T06 leave the queue', async () => {
      const first = await make('HOLD t06-first');
      await inState('running');
      const before = spawns();
      const second = await make('Create queued.txt containing exactly Q.');
      await page.locator('[data-dock][data-state="queued"], [data-dock][data-state="blocked"]').waitFor({ timeout: 30000 });
      check('T06 waiting: no stop, only leaving the queue', (await button('Hentikan').count()) === 0 && (await button('Batalkan antrean').count()) === 1);
      await shot('t06-queued');
      await button('Batalkan antrean').click();
      await status(second, 'cancelled');
      await stopClean(first);
      await sleep(3000);
      check('T06 it never ran', spawns() === before && !exists('queued.txt'), `spawns ${before} -> ${spawns()}`);
    });

    await scenario('T07 stop pressed again and again', async () => {
      const sid = await make('HOLD TOOL STUBBORN t07');
      await inState('running');
      await until('tool', async () => exists('tool.pid'), 20000);
      const since = sent.length, interrupts = logged('interrupt ');
      await button('Hentikan').evaluate((b) => { b.click(); b.click(); b.click(); });
      for (let i = 0; i < 3; i++) await dock().getByRole('button', { name: /Henti/ }).first().click({ force: true, timeout: 500 }).catch(() => {});
      await status(sid, 'cancelled', 60000);
      const stops = await commands(sid, 'session.stop');
      check('T07 one request, one command, one interruption', posts('/cancel', since) === 1 && stops.length === 1 && logged('interrupt ') === interrupts + 1, `requests ${posts('/cancel', since)}, ledger ${stops.length}, runtime ${logged('interrupt ') - interrupts}`);
    });

    await scenario('T08 the answer is lost after the server took the command', async () => {
      const sid = await make('answer t08');
      await over(sid, 1);
      await inState('completed');
      // (a) the instruction arrived, its answer did not.
      const lose = async (route) => { await route.fetch(); await route.abort(); };
      await page.route(`**/api/sessions/${sid}/messages`, lose);
      const before = spawns(), since = sent.length;
      await box().fill('Create lost.txt containing exactly L.');
      await box().press('Enter');
      await over(sid, 2);
      await until('draft gone', async () => (await box().inputValue()) === '', 15000);
      await page.unroute(`**/api/sessions/${sid}/messages`);
      check('T08a it ran once; the draft goes when the server is found to have it', spawns() === before + 1 && posts('/messages', since) === 1, `spawns +${spawns() - before}, requests ${posts('/messages', since)}`);
      // (b) also the question "did it arrive?" fails: the user presses send again.
      await page.route(`**/api/sessions/${sid}/messages`, lose);
      await page.route('**/api/requests/**', (r) => r.abort());
      const again = spawns();
      await box().fill('Create twice.txt containing exactly T.');
      await box().press('Enter');
      await over(sid, 3);
      await sleep(1500);
      check('T08b the draft stays and it is told', (await box().inputValue()) === 'Create twice.txt containing exactly T.' && (await page.getByRole('alert').count()) > 0);
      await shot('t08-answer-lost');
      await page.unroute(`**/api/sessions/${sid}/messages`);
      await box().press('Enter');
      await until('cleared', async () => (await box().inputValue()) === '', 15000);
      await sleep(2000);
      const s = await get(sid);
      check('T08b sending again with the same request runs nothing twice', s.attempts.length === 3 && spawns() === again + 1, `attempts ${s.attempts.length}, spawns +${spawns() - again}`);
      await page.unroute('**/api/requests/**');
      // (c) a stop and (d) a decision whose answers are lost.
      const held = await make('HOLD t08-stop');
      await inState('running');
      await page.route(`**/api/sessions/${held}/cancel`, lose);
      const k = sent.length;
      await button('Hentikan').click();
      await status(held, 'cancelled');
      await inState('cancelled');
      await sleep(2000);
      check('T08c the lost stop is not sent again and the state comes from the server', posts('/cancel', k) === 1 && (await commands(held, 'session.stop')).length === 1);
      const asked = await make('ASK Create lostperm.txt containing exactly P.');
      await inState('permission');
      await page.route('**/permissions/**', lose);
      const replies = logged('reply '), m = sent.length;
      await button('Izinkan sekali').click();
      await over(asked, 1);
      await inState('completed');
      await sleep(2000);
      check('T08d the lost decision is not sent again and was applied once', posts('/reply', m) === 1 && logged('reply ') === replies + 1, `requests ${posts('/reply', m)}, runtime ${logged('reply ') - replies}`);
      await page.unroute('**/permissions/**');
      // (e) the answer to "new session" is lost: the session is opened, not made a second time.
      const posted = /\/api\/sessions$/;
      await page.route(posted, async (route) => (route.request().method() === 'POST' ? lose(route) : route.continue()));
      const sessions = async () => (await api('GET', '/sessions')).body.sessions.length;
      const made = await sessions(), ran = spawns();
      await page.getByRole('button', { name: 'Sesi baru' }).first().click();
      await page.getByRole('textbox', { name: 'Instruksi pekerjaan' }).fill('Create fresh.txt containing exactly N.');
      await page.getByRole('form', { name: 'Sesi baru' }).locator('button[type=submit]').click();
      await page.getByRole('form', { name: 'Sesi baru' }).waitFor({ state: 'detached', timeout: 20000 });
      await page.unroute(posted);
      await inState('completed');
      check('T08e a new session whose answer is lost is made once and then opened', (await sessions()) === made + 1 && spawns() === ran + 1 && (await conversation()).includes('fresh.txt'), `sessions +${(await sessions()) - made}, spawns +${spawns() - ran}`);
      // (f) a second tab hears of the request first; the first tab is then reloaded.
      const two = await make('answer t08-tabs');
      await over(two, 1);
      await inState('completed');
      await page.route(`**/api/sessions/${two}/messages`, lose);
      await page.route('**/api/requests/**', (r) => r.abort());
      const k2 = spawns();
      await box().fill('Create tabs.txt containing exactly W.'); await box().press('Enter');
      await over(two, 2);
      const other = await context.newPage();
      await other.goto('http://127.0.0.1:3919/'); await other.waitForSelector('select[aria-label=Workspace]');
      await sleep(2000);
      await other.close();
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      await page.reload(); await ready(); await select(two);
      await inState('completed');
      await sleep(2000);
      check('T08f another tab cleared the list; after a reload the sent words are not left to be sent again', (await box().inputValue()) === '' && spawns() === k2 + 1, `draft ${J(await box().inputValue())}, spawns +${spawns() - k2}`);
    });

    await scenario('T09 reload while a command is under way', async () => {
      const sid = await make('HOLD TOOL STUBBORN t09');
      await inState('running');
      await until('tool', async () => exists('tool.pid'), 20000);
      const interrupts = logged('interrupt '), since = sent.length;
      await button('Hentikan').click();
      await page.reload(); await ready();
      await select(sid);
      await dock().waitFor();
      const seen = await state();
      const disabled = (await dock().getByRole('button', { name: /Henti/ }).count()) === 0 || (await dock().getByRole('button', { name: /Henti/ }).first().isDisabled());
      await shot('t09-stopping-after-reload');
      check('T09 after the reload the stop shows as under way and cannot be pressed again', seen === 'stopping' ? disabled : seen === 'cancelled', `state ${seen}, disabled ${disabled}`);
      await status(sid, 'cancelled', 60000);
      check('T09 one stop all the same', posts('/cancel', since) === 1 && logged('interrupt ') === interrupts + 1 && (await commands(sid, 'session.stop')).length === 1);
    });

    await scenario('T10 the connection goes and comes back', async () => {
      const sid = await make('ASK Create t10.txt containing exactly Z.');
      await inState('permission');
      const server = pidOf('fake-server.pid'), before = spawns();
      sh("kill $(pgrep -f '^/bin2/agent-hq-server'); true");
      await until('old', async () => (await fact('Data')) === 'Lama', 20000);
      check('T10 browser cut off: old data, nothing claimed stopped', (await fact('Koneksi')) === 'Browser terputus' && (await fact('Eksekusi')).includes('terakhir diketahui') && alive(server), await fact('Eksekusi'));
      check('T10 approving is disabled with the reason; refusing and stopping stay', (await button('Izinkan sekali').isDisabled()) && (await dock().innerText()).includes('Data lama') && !(await button('Tolak').isDisabled()) && !(await button('Hentikan').isDisabled()));
      await shot('t10-browser-cut');
      execFileSync('docker', ['exec', '-d', C, 'bash', '/work/cp.sh']);
      await until('fresh', async () => (await fact('Data')) === 'Terkini', 60000);
      await until('can approve', async () => !(await button('Izinkan sekali').isDisabled()), 30000);
      check('T10 back: current again, the same execution', spawns() === before && alive(server));
      sh("pkill -STOP -f '^/bin2/agent-hq-executor'; true");
      try {
        await inState('disconnected', page, 30000);
        check('T10 Executor silent: execution unknown, not ended; stop disabled with the reason', (await fact('Eksekusi')).includes('mungkin masih berjalan') && (await fact('Koneksi')) === 'Executor terputus' && (await button('Hentikan').isDisabled()) && (await dock().innerText()).includes('Executor') && alive(server));
        await shot('t10-executor-silent');
      } finally { sh("pkill -CONT -f '^/bin2/agent-hq-executor'; true"); }
      await inState('permission', page, 60000);
      await button('Izinkan sekali').click();
      await over(sid, 1);
      check('T10 and it can be finished, once', sh(`cat ${WS}/t10.txt`) === 'Z' && spawns() === before);
    });

    await scenario('T11 a command from an old screen', async () => {
      const sid = await make('answer t11');
      await over(sid, 1);
      const other = await context.newPage();
      let paused = false;
      await other.route(new RegExp(`/api/sessions/${sid}$`), (r) => (paused ? r.abort() : r.continue()));
      await other.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        server.onMessage((m) => { if (!paused) ws.send(m); });
      });
      other.on('response', async (r) => { if (r.url().endsWith('/cancel')) console.log('old tab stop:', r.status(), r.request().postData()); });
      await other.goto('http://127.0.0.1:3919/'); await other.waitForSelector('select[aria-label=Workspace]');
      await tab(/Comms/, other);
      await select(sid, other);
      await inState('completed', other);
      paused = true;
      await box().fill('HOLD t11-second'); await box().press('Enter');
      await inState('running');
      const before = spawns();
      await box(other).fill('Create stale.txt containing exactly S.'); await box(other).press('Enter');
      await other.getByRole('alert').first().waitFor({ timeout: 15000 });
      const told = await other.getByRole('alert').first().innerText();
      await sleep(2000);
      check('T11 an instruction from the old screen is refused and runs nothing', spawns() === before && !exists('stale.txt') && (await get(sid)).attempts.length === 2, told);
      await shot('t11-stale-instruction', other);
      // The old screen now shows attempt 2 running; attempt 3 replaces it behind its back.
      paused = false; await other.reload(); await other.waitForSelector('select[aria-label=Workspace]');
      await select(sid, other).catch(async () => { await tab(/Comms/, other); await select(sid, other); });
      await inState('running', other);
      paused = true;
      await stopClean(sid);
      await inState('cancelled');
      await box().fill('HOLD t11-third'); await box().press('Enter');
      await inState('running');
      const server = pidOf('fake-server.pid');
      // The old screen refuses in one of two ways, by what it has learnt by now: the button is off
      // until the newer instruction is on screen, or the server answers that the command is stale.
      const pressed = await button('Hentikan', other).click({ timeout: 5000 }).then(() => true, () => false);
      const off = !pressed && (await button('Hentikan', other).isDisabled());
      if (pressed) await other.getByRole('alert').first().waitFor({ timeout: 15000 }).catch(async () => { await shot('t11-debug', other); console.log('old tab:', (await dock(other).innerText()).replace(/\n/g, ' ')); });
      await sleep(2000);
      const s = await get(sid);
      const why = pressed ? await other.getByRole('alert').first().innerText() : (await dock(other).innerText()).replace(/\n/g, ' ');
      check('T11 a stop from the old screen does not touch the newer instruction', (pressed || off) && s.status === 'running' && s.attempts.length === 3 && alive(server), `${s.status}; ${pressed ? 'pressed' : 'button off'}; ${why}`);
      const old = s.attempts[1].attempt_id;
      const a = await api('POST', `/sessions/${sid}/cancel`, { attempt_id: old });
      const b = await api('POST', `/sessions/${sid}/permissions/per_old/reply`, { decision: 'once', attempt_id: old });
      check('T11 the server refuses both for an earlier attempt', a.body.error_code === 'STALE_COMMAND' && b.body.error_code === 'STALE_COMMAND', `${a.body.error_code} ${b.body.error_code}`);
      await other.close();
      await stopClean(sid);
    });

    await scenario('T12 somebody without the right', async () => {
      const sid = await make('HOLD t12');
      await inState('running');
      sh(`echo "CREATE user_account SET principal='intruder', password_hash=(SELECT VALUE password_hash FROM user_account WHERE principal='owner')[0], created_ms=1;" | /bin2/surreal sql --endpoint http://127.0.0.1:18002 -u root -p r4-synthetic --ns r4 --db r4`);
      const attempt = (await get(sid)).attempts[0].attempt_id;
      const server = pidOf('fake-server.pid'), before = spawns();
      const stranger = await ui.browser.newContext();
      const p = await stranger.newPage();
      await p.goto('http://127.0.0.1:3919/');
      await p.fill('input[autocomplete=username]', 'intruder');
      await p.fill('input[type=password]', 'r4-synthetic-owner-pass');
      await p.click('button[type=submit]');
      await p.waitForSelector('select[aria-label=Workspace]');
      const call = (path, body, csrf = true) => p.evaluate(async ([path, body, csrf]) => {
        const r = await fetch('/api' + path, { method: 'POST', credentials: 'include', headers: { 'content-type': 'application/json', ...(csrf ? { 'x-ahq-csrf': '1' } : {}) }, body: JSON.stringify(body) });
        return r.status;
      }, [path, body, csrf]);
      const tried = [
        await call(`/sessions/${sid}/cancel`, { attempt_id: attempt }),
        await call(`/sessions/${sid}/messages`, { prompt: 'x', client_request_id: 'intruder-0001' }),
        await call(`/sessions/${sid}/permissions/per_x/reply`, { decision: 'once' }),
        await call(`/sessions/${sid}/recovery`, { action: 'check_again', attempt_id: attempt, phase: 'RUNNING' }),
      ];
      check('T12 another account: every command refused', tried.every((c) => c === 403 || c === 404), J(tried));
      check('T12 another account does not even see it', (await p.locator(`[data-session-row="${sid}"]`).count()) === 0);
      await p.evaluate(async () => { await fetch('/api/auth/logout', { method: 'POST', credentials: 'include', headers: { 'x-ahq-csrf': '1' } }); });
      const anonymous = await call(`/sessions/${sid}/cancel`, {});
      const forged = await page.evaluate(async (sid) => (await fetch(`/api/sessions/${sid}/cancel`, { method: 'POST', credentials: 'include' })).status, sid);
      check('T12 signed out, and without the CSRF header, refused', anonymous === 401 && forged === 403, `${anonymous} ${forged}`);
      check('T12 the execution is untouched', (await get(sid)).status === 'running' && alive(server) && spawns() === before);
      await stranger.close();
      await stopClean(sid);
    });

    await scenario('T13 a stop that cannot be proven', async () => {
      const sid = await make('DAEMON HOLD t13');
      await inState('running');
      await until('daemon', async () => exists('tool.pid'), 20000);
      const daemon = pidOf('tool.pid'), before = spawns();
      await button('Hentikan').click();
      await inState('stop_unverified', page, 60000);
      check('T13 not called stopped: the process still runs', alive(daemon) && (await fact('Eksekusi')) === 'Penghentian belum terverifikasi', `pid ${daemon}`);
      check('T13 repeat, check and recovery are offered; sending is blocked', (await button('Ulangi penghentian').count()) === 1 && (await button('Periksa lagi').count()) === 1 && (await button('Detail & pemulihan').count()) === 1 && (await box().count()) === 0);
      await shot('t13-stop-unverified');
      await button('Detail & pemulihan').click();
      await page.getByRole('region', { name: /Keberlanjutan|Pemulihan/ }).first().waitFor({ timeout: 8000 }).catch(() => {});
      await shot('t13-recovery-detail');
      await page.getByRole('button', { name: 'Detail sesi' }).first().click();
      await button('Periksa lagi').click();
      await sleep(3000);
      check('T13 checking sends no instruction and claims nothing', spawns() === before && (await state()) === 'stop_unverified' && alive(daemon));
      sh(`kill -9 ${daemon}; true`);
      await button('Ulangi penghentian').click();
      await status(sid, 'cancelled', 60000);
      await inState('cancelled');
      check('T13 repeated after the process ended: now proven', (await commands(sid, 'session.stop')).length === 2 && spawns() === before);
    });

    await scenario('T14 an unknown outcome', async () => {
      const sid = await make('DAEMON Create u.txt containing exactly U.');
      await inState('unknown', page, 60000);
      const daemon = pidOf('tool.pid'), before = spawns();
      check('T14 not done and not stopped; no new instruction', (await fact('Eksekusi')) === 'Status belum pasti' && (await box().count()) === 0 && alive(daemon));
      await shot('t14-unknown');
      await button('Periksa lagi').click();
      await sleep(2000);
      check('T14 checking again keeps it unknown while the process lives', (await state()) === 'unknown' && spawns() === before);
      sh(`kill -9 ${daemon}; true`);
      await until('settled', async () => {
        if ((await state()) === 'unknown') await button('Periksa lagi').click({ timeout: 1000 }).catch(() => {});
        return (await get(sid)).status !== 'unknown';
      }, 60000, 2000);
      const s = await get(sid);
      check('T14 settled by evidence, not by the button', ['completed', 'failed', 'cancelled'].includes(s.status) && spawns() === before, s.status);
    });

    await scenario('T15 a further instruction', async () => {
      const sid = await make('answer t15');
      await over(sid, 1);
      await inState('completed');
      const native = (await get(sid)).native_session_id, before = spawns();
      await box().fill('Create t15.txt containing exactly F.'); await box().press('Enter');
      await box().press('Enter').catch(() => {});
      const s = await over(sid, 2);
      check('T15 one more execution in the same native session', spawns() === before + 1 && s.attempts[1].native_session_id === native && sh(`cat ${WS}/t15.txt`) === 'F');
      await shot('t15-follow-up');
    });

    await scenario('T17 Office and Comms during an execution', async () => {
      const sid = await make('HOLD t17');
      await inState('running');
      await tab(/Office/);
      await page.waitForSelector(`[data-character="${sid}"]`, { timeout: 30000 });
      await sleep(2500);
      await page.locator(`[data-character="${sid}"]`).click({ force: true });
      const card = page.locator('[data-agent-card]').getByRole('button', { name: /Buka panel|Buka percakapan/ });
      if (!(await dock().isVisible().catch(() => false))) await card.first().click().catch(() => {});
      if ((await page.locator('[data-conversation-pane]').count()) > 0) await tab(/Office/);
      await inState('running');
      check('T17 the inspector of the Office has the same dock', (await button('Hentikan').count()) === 1 && (await fact('Eksekusi')) === 'Berjalan' && (await page.locator('[data-dock]').count()) === 1);
      await shot('t17-office-dock');
      await tab(/Comms/);
      await select(sid);
      await inState('running');
      await tab(/Office/);
      await inState('running');
      const before = spawns(), since = sent.length;
      await button('Hentikan').click();
      await status(sid, 'cancelled');
      await inState('cancelled');
      check('T17 stopped from the Office: one command; the panel stays open', posts('/cancel', since) === 1 && spawns() === before && (await dock().isVisible()));
      await shot('t17-office-stopped');
      await tab(/Comms/);
      await inState('cancelled');
    });

    await scenario('T18 two tabs control one session', async () => {
      const sid = await make('answer t18');
      await over(sid, 1);
      const other = await context.newPage();
      await other.goto('http://127.0.0.1:3919/'); await other.waitForSelector('select[aria-label=Workspace]');
      await tab(/Comms/, other);
      await select(sid, other);
      await inState('completed'); await inState('completed', other);
      const before = spawns();
      await box().fill('HOLD t18-left'); await box(other).fill('HOLD t18-right');
      await Promise.all([box().press('Enter'), box(other).press('Enter')]);
      await inState('running'); await inState('running', other);
      await sleep(2000);
      check('T18 two different instructions at once: exactly one runs', spawns() === before + 1 && (await get(sid)).attempts.length === 2, `spawns +${spawns() - before}`);
      const interrupts = logged('interrupt ');
      await Promise.all([button('Hentikan').click(), button('Hentikan', other).click({ timeout: 3000 }).catch(() => {})]);
      await status(sid, 'cancelled', 60000);
      await inState('cancelled'); await inState('cancelled', other);
      check('T18 both press stop: one interruption, both show the result', logged('interrupt ') === interrupts + 1, `runtime ${logged('interrupt ') - interrupts}, ledger ${(await commands(sid, 'session.stop')).length}`);
      await other.close();
      const asked = await make('ASK Create t18.txt containing exactly B.');
      const second = await context.newPage();
      await second.goto('http://127.0.0.1:3919/'); await second.waitForSelector('select[aria-label=Workspace]');
      await tab(/Comms/, second); await select(asked, second);
      await inState('permission'); await inState('permission', second);
      const replies = logged('reply ');
      await Promise.all([button('Izinkan sekali').click(), button('Tolak', second).click({ timeout: 3000 }).catch(() => {})]);
      await over(asked, 1);
      await sleep(1500);
      const answers = (await commands(asked, 'session.permission'));
      check('T18 opposite answers at once: one decision reaches the runtime', logged('reply ') === replies + 1 && answers.length === 1, `runtime ${logged('reply ') - replies}, ledger ${answers.length}`);
      await second.close();
    });

    await scenario('small screens and keyboard', async () => {
      const sid = await make('HOLD small');
      await inState('running');
      for (const [width, height] of [[1024, 768], [768, 800], [390, 700]]) {
        await page.setViewportSize({ width, height });
        await sleep(800);
        const row = page.locator(`[data-session-row="${sid}"]`);
        if (width < 768 && (await row.isVisible())) await row.click();
        const b = await button('Hentikan').boundingBox();
        const t = await dock().boundingBox();
        const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
        check(`${width}px: stop and dock are in reach, no sideways scroll`, b && b.x >= 0 && b.x + b.width <= width && b.y + b.height <= height && t && overflow <= 0, J({ b, overflow }));
        await shot(`small-${width}`);
      }
      await page.setViewportSize({ width: 1440, height: 900 });
      await sleep(500);
      // The narrow screen closed the list; it stays closed until it is opened again.
      const reopen = page.getByRole('button', { name: 'Buka daftar sesi' });
      if (await reopen.isVisible()) await reopen.click();
      await button('Info sesi').focus();
      await page.keyboard.press('Shift+Tab');
      check('keyboard: stop is reached with Tab and used with Enter', (await page.evaluate(() => document.activeElement?.textContent?.trim())) === 'Hentikan');
      await page.keyboard.press('Enter');
      await status(sid, 'cancelled');
    });

    // Last: the provider is held afterwards, for every session of this model.
    await scenario('T16 quota used up', async () => {
      const sid = await make('PFAIL:free-limit t16');
      await over(sid, 1);
      await inState('quota', page, 60000);
      const before = spawns();
      check('T16 quota is its own state', (await fact('Eksekusi')) === 'Kuota habis' && (await button('Hentikan').count()) === 0);
      const main = await page.locator('[data-conversation-pane]').innerText();
      check('T16 the reason is said once, above its buttons', main.split('Kuota model habis').length === 2 && (await button('Tandai sudah ditangani').count()) === 1, J((await dock().innerText()).replace(/\n/g, ' ')));
      await shot('t16-quota');
      await box().fill('Create after.txt containing exactly A.'); await box().press('Enter');
      await button('Coba lagi').waitFor({ timeout: 40000 });
      await sleep(3000);
      check('T16 a further instruction waits; nothing runs while the allowance is used up', spawns() === before && !exists('after.txt') && (await state()) === 'blocked', `${await state()} spawns +${spawns() - before}`);
      await shot('t16-quota-waiting');
      await button('Coba lagi').click();
      await page.locator('[data-quota-release] [data-affected]').waitFor({ timeout: 20000 });
      await page.getByRole('button', { name: 'Coba satu instruksi' }).click();
      await over(sid, 2);
      await sleep(1500);
      check('T16 "Coba lagi" lets exactly that one instruction run', spawns() === before + 1 && sh(`cat ${WS}/after.txt`) === 'A', `spawns +${spawns() - before}`);
    });
  } finally {
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
    console.log(`TOTAL ${count} checks, ${bad} not ok`);
    await ui.browser.close();
  }
  process.exit(bad ? 1 : 0);
})().catch((e) => { console.error(e); process.exit(1); });
