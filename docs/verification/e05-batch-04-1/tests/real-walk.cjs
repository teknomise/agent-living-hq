// Batch 4.1 walkthrough: real Chrome -> built UI -> Control Plane -> Executor -> OpenCode 2.5.1 (empty
// HOME, built-in free route), one disposable workspace, ONE native execution at a time. The other two
// sessions wait in the real queue. Recorded for the video.
// usage: SP=<scratch> ../../e05-batch-03-3/tests/run.sh real ../../e05-batch-04-1/tests/real-walk.cjs
const { open, sh, sleep } = require('../../e05-batch-02-1/tests/common.cjs');
const { execFileSync } = require('child_process');
const fs = require('fs');
const C = process.env.AHQ_C, OUT = process.env.SHOTS;
const J = JSON.stringify;
let bad = 0;
let count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready } = ui;
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const spawns = () => Number(sh('cat /work/state/spawn-count.txt'));
  const frames = `${OUT}/frames`;
  fs.mkdirSync(frames, { recursive: true });
  const times = [];
  let busy = false;
  const recorder = setInterval(async () => {
    if (busy) return;
    busy = true;
    try {
      const at = Date.now();
      await page.screenshot({ path: `${frames}/${String(times.length).padStart(5, '0')}.jpg`, type: 'jpeg', quality: 60 });
      times.push(at);
    } catch { /* between two pages */ }
    busy = false;
  }, 500);
  const shot = async (name) => { await sleep(300); await page.screenshot({ path: `${OUT}/real-${name}.png` }); };
  const panel = (i) => page.locator(`[data-panel="${i}"]`);
  const ids = () => page.$$eval('[data-panel]', (els) => els.map((e) => e.dataset.panelSession ?? null));
  const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem('ahq.multi.v1.owner') ?? 'null'));
  const step = (ms = 1400) => sleep(ms);
  const openMulti = async () => { await page.getByRole('tab', { name: /Multi/ }).first().click(); await page.waitForSelector('[data-multi]'); await step(800); };
  const pick = async (i, sid) => {
    await panel(i).getByRole('button', { name: /Pilih sesi/ }).click();
    await step(700);
    await page.locator(`[data-pick="${sid}"]`).click();
    await step();
  };
  const mode = async (label) => { await page.getByRole('button', { name: label, exact: true }).click(); await step(); };

  try {
    await ui.signIn();
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    const make = async (prompt, key) => (await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: key })).body.id;
    const one = await make('Create a file named one.txt whose whole content is ONE. Do it by running exactly this shell command and nothing else: echo ONE > one.txt', 'e0541-walk-0001');
    await until('asks', async () => (await get(one)).pending_permissions?.length, 150000);
    const two = await make('Do not use any tool. Reply with the single word DUA.', 'e0541-walk-0002');
    const three = await make('Do not use any tool. Reply with the single word TIGA.', 'e0541-walk-0003');

    await openMulti();
    await pick(0, one);
    await pick(1, two);
    check('two sessions side by side', J(await ids()) === J([one, two]), J(await ids()));
    check('the first waits for permission', /izin/i.test(await panel(0).locator('[data-panel-status]').innerText()));
    check('the second waits in the real queue and says its place', /Posisi dalam antrean Anda: \d/.test(await panel(1).innerText()), (await panel(1).innerText()).slice(0, 200));
    check('nothing says LIVE while it only waits or queues', (await page.locator('[data-panel] header', { hasText: 'LIVE' }).count()) === 0);
    await shot('01-split');
    await page.getByRole('button', { name: 'Tukar posisi panel' }).click();
    await step();
    check('the two change places', J(await ids()) === J([two, one]));
    await mode('Grid');
    await pick(2, three);
    check('three sessions in the grid', (await ids()).filter(Boolean).length === 3);
    await shot('02-grid');
    await panel(1).getByRole('button', { name: 'Perbesar panel' }).click();
    await step(1800);
    await shot('03-enlarged-permission');
    await page.keyboard.press('Escape');
    await step();
    check('Escape brings the grid back', (await ids()).length === 4 && (await page.locator('[data-panel]').first().isVisible()));
    await mode('Focus');
    await panel(2).getByRole('button', { name: /panel utama/ }).first().click();
    await step();
    await shot('04-focus');
    await panel(1).getByRole('button', { name: /panel utama/ }).first().click();
    await step();

    // The decision is taken in the panel; only then does the runtime go on, one instruction at a time.
    await panel(1).getByRole('button', { name: 'Izinkan sekali' }).first().click();
    const finish = (sid) => until('over', async () => {
      const s = await get(sid);
      if (s.pending_permissions?.length) await page.getByRole('button', { name: 'Izinkan sekali' }).first().click({ timeout: 2000 }).catch(() => {});
      return s.attempts.at(-1).terminal ? s : null;
    }, 240000, 500);
    const a = await finish(one);
    check('allowed in the panel: the tool ran', sh('cat /work/ws/e07-ws/one.txt') === 'ONE' && a.status === 'completed', a.status);
    const b = await finish(two);
    const c = await finish(three);
    await step(2000);
    const limited = [b, c].some((s) => /usage limit|rate.?limit|quota/i.test(s.attempts.at(-1).output ?? ''));
    check('the two queued sessions ran after it', !limited && b.status === 'completed' && c.status === 'completed', `${b.status} ${c.status} limited=${limited}`);
    check('one native execution per instruction, never two at once', spawns() === 3, String(spawns()));
    await shot('05-all-done');

    const before = await stored();
    await panel(before.active).getByRole('button', { name: 'Pilihan panel' }).click();
    await step(700);
    await page.getByRole('button', { name: 'Buka di Comms' }).click();
    await step(1800);
    await shot('06-comms');
    check('Comms opens the session of that panel', (await page.locator(`[data-session-row="${before.slots[before.active]}"][aria-current=true]`).count()) === 1);
    await openMulti();
    check('back in Multi the arrangement is as before', J((await stored()).slots) === J(before.slots));
    await page.reload(); await ready();
    await page.waitForSelector('[data-multi]');
    await step(2500);
    check('after a reload: mode, order and active panel', J(await stored()) === J(before) && (await page.getAttribute('[data-multi]', 'data-mode')) === 'focus', J(await stored()));
    await shot('07-after-reload');

    sh("kill $(pgrep -f '^/bin2/agent-hq-server'); true");
    await page.waitForSelector('[data-panel-connection="Terputus"]', { timeout: 30000 });
    await step(1500);
    await shot('08-disconnected');
    check('server gone: the panels say disconnected and keep their history', (await page.locator('[data-panel-connection="Terputus"]').count()) === 3);
    execFileSync('docker', ['exec', '-d', C, 'bash', '/work/cp.sh']);
    await until('back', async () => (await page.locator('[data-panel-connection="Terputus"]').count()) === 0, 60000);
    await step(2000);
    check('after it is back nothing was run again', spawns() === 3, String(spawns()));

    await panel(before.active).getByRole('button', { name: 'Pilihan panel' }).click();
    await page.getByRole('button', { name: 'Lihat di Office' }).click();
    await page.waitForSelector('[data-character]', { timeout: 30000 });
    await step(2500);
    await shot('09-office');
    check('the Office shows the agent of that panel', (await page.locator(`[data-character="${before.slots[before.active]}"]`).count()) === 1);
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
