// Batch 4.2 walkthrough: real Chrome -> built UI -> Control Plane -> Executor -> OpenCode 2.5.1 (empty
// HOME, built-in free route), one disposable workspace, ONE native execution at a time. Three sessions
// are watched and driven from Multi: one asks, two wait in the real queue; the second is stopped while
// it runs. Recorded for the video.
// usage: SP=<scratch> ../../e05-batch-03-3/tests/run.sh real ../../e05-batch-04-2/tests/real-walk.cjs
const { open, sh, sleep } = require('../../e05-batch-02-1/tests/common.cjs');
const fs = require('fs');
const OUT = process.env.SHOTS;
const J = JSON.stringify;
const WS = '/work/ws/e07-ws';
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready, context } = ui;
  // When each permission request first stood on the screen.
  await context.addInitScript(() => {
    window.__seen = {};
    new MutationObserver(() => {
      for (const el of document.querySelectorAll('[data-request-id]')) window.__seen[el.dataset.requestId] ??= Date.now();
    }).observe(document, { subtree: true, childList: true });
  });
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const spawns = () => Number(sh('cat /work/state/spawn-count.txt 2>/dev/null || echo 0'));
  const file = (f) => sh(`cat ${WS}/${f} 2>/dev/null || echo -`);
  const frames = `${OUT}/frames42`;
  if (fs.existsSync(frames)) fs.renameSync(frames, `${frames}.${Date.now()}`);
  fs.mkdirSync(frames, { recursive: true });
  const times = [];
  let busy = false;
  const recorder = setInterval(async () => {
    if (busy || process.env.NOREC) return;
    busy = true;
    try {
      const at = Date.now();
      await page.screenshot({ path: `${frames}/${String(times.length).padStart(5, '0')}.jpg`, type: 'jpeg', quality: 60 });
      times.push(at);
    } catch { /* between two pages */ }
    busy = false;
  }, 500);
  const shot = async (name) => { await sleep(300); await page.screenshot({ path: `${OUT}/real-${name}.png` }); };
  const panel = (sid) => page.locator(`[data-panel-session="${sid}"]`);
  const state = async (sid) => (await panel(sid).locator('[data-panel-status]').innerText()).trim();
  const talk = async (sid) => panel(sid).locator('[data-conversation]').innerText();
  const step = (ms = 1500) => sleep(ms);
  /** Allows in the panel of that session: a change without its content is read first. */
  const allow = async (sid) => {
    const read = panel(sid).getByRole('button', { name: 'Baca & putuskan' });
    const direct = panel(sid).getByRole('button', { name: 'Izinkan sekali' });
    await read.or(direct).first().waitFor({ timeout: 30000 });
    if (await read.count()) {
      await read.first().click();
      await step(2500);
      await shot(`read-${sid.slice(-4)}`);
      await page.locator('[data-permission-window]').getByRole('button', { name: 'Izinkan sekali' }).click();
    } else {
      await step(1500);
      await direct.first().click();
    }
  };

  try {
    await ui.signIn();
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    const make = async (prompt, key) => (await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: key })).body.id;
    const one = await make('Create a file named one.txt whose whole content is ONE. Do it by running exactly this shell command and nothing else: echo ONE > one.txt', 'e0542-walk-0001');
    await until('asks', async () => (await get(one)).pending_permissions?.length, 150000);
    const two = await make('Run exactly this shell command and nothing else, and wait for it to end: sleep 90; echo DUA > two.txt', 'e0542-walk-0002');
    const three = await make('Do not use any tool. Reply with the single word TIGA.', 'e0542-walk-0003');

    await page.evaluate((v) => localStorage.setItem('ahq.multi.v1.owner', v), J({ mode: 'grid', slots: [one, two, three, null], active: 0, ratio: 0.5 }));
    await page.reload(); await ready();
    await page.getByRole('tab', { name: /Multi/ }).first().click();
    await page.waitForSelector('[data-multi]');
    await panel(one).locator('[data-request-id]').first().waitFor({ timeout: 30000 });
    const openSince = Date.now();
    await step(2500);
    check('one waits for permission, two wait in the queue', /izin/i.test(await state(one)) && /antre/i.test(await state(two)) && /antre/i.test(await state(three)), J([await state(one), await state(two), await state(three)]));
    check('each queued panel says its own place', /antrean Anda: 1/.test(await panel(two).innerText()) && /antrean Anda: 2/.test(await panel(three).innerText()));
    check('only one process has been started', spawns() === 1, String(spawns()));
    await shot('01-asks-and-queue');

    await panel(three).locator('header h3').click();
    await step();
    await panel(one).locator('header h3').click();
    await step();
    await allow(one);
    await until('one over', async () => { const s = await get(one); return s.attempts.at(-1).terminal ? s : null; }, 240000, 500);
    check('allowed in its panel: the tool ran and wrote its own file', file('one.txt') === 'ONE' && (await get(one)).status === 'completed');

    // The queue moves on: the second runs and asks, the third moves up.
    await panel(two).locator('[data-request-id]').first().waitFor({ timeout: 240000 });
    await step(2500);
    check('the queue handed over: the second asks, the third is first in line', /izin/i.test(await state(two)) && /antrean Anda: 1/.test(await panel(three).innerText()), J([await state(two), await state(three)]));
    check('the finished panel shows finished', /selesai/i.test(await state(one)), await state(one));
    await shot('02-handover');
    await panel(two).locator('header h3').click();
    await step();
    // The runtime may ask more than once for the same command; each request has its own id.
    const asked = (await get(two)).pending_permissions.map((p) => p.id);
    console.log(`REQUESTS of the second session: ${J(asked)}`);
    check('every request of it has its own card', new Set(asked).size === asked.length && (await panel(two).locator('[data-request-id]').count()) === asked.length, J(asked));
    for (let k = 0; k < 4 && (await panel(two).locator('[data-request-id]').count()); k++) {
      await allow(two);
      await step(2500);
    }
    await until('two runs', async () => (await get(two)).status === 'running', 120000, 300);
    await panel(two).getByRole('button', { name: 'Hentikan' }).waitFor({ timeout: 60000 });
    await step(5000);
    check('the second runs while the third still waits, one process each', spawns() === 2 && /antre/i.test(await state(three)), J([spawns(), await state(three)]));
    await shot('03-running-before-stop');

    const attempt = (await get(two)).attempts.at(-1).attempt_id;
    await panel(two).getByRole('button', { name: 'Hentikan' }).click();
    const stopped = await until('two stopped', async () => { const s = await get(two); return s.attempts.at(-1).terminal ? s : null; }, 120000, 500);
    const stops = [];
    for (const sid of [one, two, three]) stops.push(((await api('GET', `/sessions/${sid}/commands`)).body.commands).filter((c) => c.type === 'session.stop'));
    check('stopped, on the attempt that ran', stopped.status === 'cancelled' && stopped.attempts.at(-1).attempt_id === attempt, stopped.status);
    check('one stop command in the ledger, on that session alone', J(stops.map((s) => s.length)) === '[0,1,0]' && stops[1][0].attempt_id === attempt, J(stops.map((s) => s.length)));
    await step(2500);
    await shot('04-stopped');

    const done = await until('three over', async () => { const s = await get(three); return s.attempts.at(-1).terminal ? s : null; }, 240000, 500);
    await step(4000);
    const limited = /usage limit|rate.?limit|quota/i.test(done.attempts.at(-1).output ?? '');
    check('the third ran after the stop', !limited && done.status === 'completed', `${done.status} limited=${limited}`);
    check('the answer is in the third panel and in no other', /TIGA/.test(await talk(three)) && !/TIGA/.test(await talk(one)) && !/TIGA/.test(await talk(two)));
    check('the stopped command never wrote its file', file('two.txt') === '-', file('two.txt'));
    check('three processes for three instructions, never two at once', spawns() === 3, String(spawns()));
    await shot('05-all-done');

    const seen = await page.evaluate(() => window.__seen);
    const att = (await api('GET', '/attention')).body;
    const items = (att.items ?? att.attention ?? att).filter((i) => i.kind === 'permission');
    const shown = items.filter((i) => seen[i.native_request_id]);
    // A request asked before the page was open says nothing about how fast the page is.
    const waits = shown.filter((i) => i.created_ms > openSince).map((i) => seen[i.native_request_id] - i.created_ms);
    console.log(`LATENCY permission recorded by the server -> card on screen, page already open (ms): ${J(waits)}; asked before it was open: ${shown.length - waits.length}`);
    check('every request was shown', shown.length === items.length && items.length >= 2, `${shown.length}/${items.length}`);
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
  } catch (e) {
    check('script', false, String(e).slice(0, 900));
    await page.screenshot({ path: `${OUT}/real-99-trouble.png` }).catch(() => {});
  }
  clearInterval(recorder);
  await sleep(800);
  fs.writeFileSync(`${frames}/times.json`, J(times));
  await ui.browser.close();
  console.log(`${count - bad} of ${count} checks passed (real OpenCode)`);
  process.exit(bad ? 1 : 0);
})();
