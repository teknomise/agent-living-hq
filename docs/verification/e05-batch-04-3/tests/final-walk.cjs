// E05 batch 4.3: the closing walkthrough of Multi-Agent, 18 steps through the browser. Real Chrome ->
// built UI -> Control Plane -> Executor -> runtime; ONE native execution at a time. What happened is
// checked on the server side: API, command ledger, spawn count, attempt ids, files. Recorded.
// usage: SP=<scratch> ../../e05-batch-03-3/tests/run.sh real|fake ../../e05-batch-04-3/tests/final-walk.cjs
// real = OpenCode 2.5.1 on its free route; fake = the deterministic runtime of the backend tests.
const { open, sh, sleep } = require('../../e05-batch-02-1/tests/common.cjs');
const fs = require('fs');
const OUT = process.env.SHOTS, REAL = process.env.MODE === 'real';
const J = JSON.stringify;
const WS = '/work/ws/e07-ws';
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const P = REAL ? {
  one: 'Create a file named one.txt whose whole content is ONE. Do it by running exactly this shell command and nothing else: echo ONE > one.txt',
  two: 'Run exactly this shell command and nothing else, and wait for it to end: sleep 90; echo DUA > two.txt',
  three: 'Do not use any tool. Reply with the single word TIGA.',
  more: 'Do not use any tool. Reply with the single word EMPAT.',
} : {
  one: 'ASK Create one.txt containing exactly ONE.',
  two: 'HOLD payload-DUA',
  three: 'answer payload-TIGA',
  more: 'answer payload-EMPAT',
};

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready } = ui;
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const spawns = () => Number(sh('cat /work/state/spawn-count.txt 2>/dev/null || echo 0'));
  const file = (f) => sh(`cat ${WS}/${f} 2>/dev/null || echo -`);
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
  const shot = async (name) => { await sleep(300); await page.screenshot({ path: `${OUT}/final-${name}.png` }); };
  const step = (ms = 1500) => sleep(ms);
  const tab = async (name) => { await page.getByRole('tab', { name }).first().click(); await step(1200); };
  const panel = (sid) => page.locator(`[data-panel-session="${sid}"]`);
  const state = async (sid) => (await panel(sid).locator('[data-panel-status]').innerText()).trim();
  const slots = () => page.$$eval('[data-panel]', (els) => els.map((e) => e.dataset.panelSession ?? null));
  const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem('ahq.multi.v1.owner') ?? 'null'));
  const mode = async (label) => { await page.getByRole('button', { name: label, exact: true }).click(); await step(); };
  const menu = async (sid, item) => {
    await panel(sid).getByRole('button', { name: 'Pilihan panel' }).click();
    await step(700);
    await page.getByRole('button', { name: item }).first().click();
    await step();
  };
  const over = (sid, k, ms = 240000) => until(`attempt ${k} over`, async () => { const s = await get(sid); return s.attempts.length === k && s.attempts[k - 1].terminal ? s : null; }, ms, 500);
  /** Allows in the panel of that session; a change whose content is not given is read first. */
  const allow = async (sid, name) => {
    const read = panel(sid).getByRole('button', { name: 'Baca & putuskan' });
    const direct = panel(sid).getByRole('button', { name: 'Izinkan sekali' });
    await read.or(direct).first().waitFor({ timeout: 30000 });
    if (await read.count()) {
      await read.first().click();
      await step(2500);
      await shot(name);
      await page.locator('[data-permission-window]').getByRole('button', { name: 'Izinkan sekali' }).click();
    } else {
      await step(2000);
      await shot(name);
      await direct.first().click();
    }
    await step(2000);
  };

  try {
    await ui.signIn(); // 1
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    await tab(/Office/); // 2
    await shot('01-office-empty');

    const made = [];
    for (const prompt of [P.one, P.two, P.three]) { // 3
      const before = (await api('GET', '/sessions')).body.sessions.map((s) => s.id);
      await page.getByRole('button', { name: 'Sesi baru' }).first().click();
      await page.getByRole('textbox', { name: 'Instruksi pekerjaan' }).fill(prompt);
      await step(700);
      await page.getByRole('form', { name: 'Sesi baru' }).locator('button[type=submit]').click();
      const sid = await until('made', async () => (await api('GET', '/sessions')).body.sessions.find((s) => !before.includes(s.id))?.id, 60000);
      made.push(sid);
      if (made.length === 1) await until('asks', async () => (await get(sid)).pending_permissions?.length, 150000);
      else await step(2000);
    }
    const [one, two, three] = made;
    check('step 3: three sessions from the form, each with its own instruction', new Set(made).size === 3 && (await Promise.all(made.map(get))).every((s, i) => s.attempts[0].prompt === [P.one, P.two, P.three][i]));

    await tab(/Multi/); // 4, 5
    await mode('Grid');
    for (const [i, sid] of made.entries()) {
      if ((await slots())[i] === sid) continue;
      await page.locator(`[data-panel="${i}"]`).getByRole('button', { name: /Pilih sesi/ }).click();
      await step(700);
      await page.locator(`[data-pick="${sid}"]`).click();
      await step();
    }
    check('step 4-5: the three stand in the grid', J((await slots()).slice(0, 3)) === J(made), J(await slots()));
    await step(2000);
    check('step 6: one needs you, two wait in the queue, one process', /izin/i.test(await state(one)) && /antre/i.test(await state(two)) && /antre/i.test(await state(three)) && spawns() === 1, J([await state(one), await state(two), await state(three), spawns()]));
    await shot('02-grid');

    await panel(three).locator('header h3').click();
    await step();
    await page.locator('[aria-label^="Needs you "]').first().click(); // 7
    await step(1800);
    check('step 7: Needs you lists the request and offers no approval there', (await page.locator('[data-attention-id]').count()) >= 1 && (await page.getByRole('button', { name: 'Izinkan sekali' }).filter({ has: page.locator('xpath=ancestor::*[@data-attention-id]') }).count()) === 0);
    await shot('03-needs-you');
    await page.getByRole('button', { name: /^Buka sesi / }).first().click();
    await step();
    check('step 7: it leads to the panel that asks', (await panel(one).getAttribute('data-active')) !== null);

    await allow(one, '04-read-before-allowing'); // 8
    await over(one, 1);
    check('step 8: allowed in its panel, the tool wrote its own file', file('one.txt') === 'ONE' && (await get(one)).status === 'completed');

    // The second gets its turn; the real runtime asks first.
    await until('two runs', async () => {
      if ((await get(two)).pending_permissions?.length) await allow(two, '05-second-asks');
      return (await get(two)).status === 'running' && !(await get(two)).pending_permissions?.length;
    }, 240000, 500);
    await step(3000);

    await mode('Focus'); // 9
    await shot('06-focus');
    check('step 9: focus keeps the three', J((await slots()).filter(Boolean).sort()) === J([...made].sort()));
    const order = (await stored()).slots;
    await panel(one).getByRole('button', { name: 'Pilihan panel' }).click(); // 10
    await step(700);
    await page.getByRole('button', { name: /^Tukar dengan/ }).first().click();
    await step(2000);
    const swapped = (await stored()).slots;
    check('step 10: two panels changed places, no session lost', J(swapped) !== J(order) && J([...swapped].sort()) === J([...order].sort()), J([order, swapped]));
    await shot('07-swapped');

    await menu(one, 'Buka di Comms'); // 11
    check('step 11: Comms shows that session', (await page.locator(`[data-session-row="${one}"][aria-current=true]`).count()) === 1);
    const box = page.getByRole('textbox', { name: 'Instruksi' });
    await box.fill(P.more); // 12
    await step(700);
    await box.press('Enter');
    await until('second attempt', async () => (await get(one)).attempts.length === 2, 60000);
    await step(2500);
    check('step 12: the follow-up is taken for that session and waits its turn', (await get(one)).status === 'queued' && (await get(two)).attempts.length === 1 && (await get(three)).attempts.length === 1);
    await shot('08-comms-follow-up');

    await tab(/Multi/); // 13
    check('step 13: back in Multi as it was left', J((await stored()).slots) === J(swapped));
    const attempt = (await get(two)).attempts[0].attempt_id;
    const side = panel(two).getByRole('button', { name: /panel utama/ });
    if (await side.count()) { await side.first().click(); await step(); }
    await panel(two).getByRole('button', { name: 'Hentikan' }).click(); // 14
    const stopped = await over(two, 1, 120000);
    check('step 14: the running one is stopped, on the attempt that ran', stopped.status === 'cancelled' && stopped.attempts[0].attempt_id === attempt, stopped.status);
    await step(2000);
    await shot('09-stopped');

    const t = await over(three, 1);
    const o = await over(one, 2);
    await step(2500);
    const kept = await stored();
    await page.reload(); await ready(); // 15
    await page.waitForSelector('[data-multi]');
    await step(3000);
    check('step 16: after a reload the arrangement and the identities are the same', J(await stored()) === J(kept) && J((await slots()).filter(Boolean).sort()) === J([...made].sort()), J(await stored()));
    await shot('10-after-reload');

    await tab(/Office/); // 17
    await shot('11-office-end');
    const cards = [];
    for (const sid of made) {
      await page.keyboard.press('Escape'); // the card of the one before covers part of the floor
      await step(700);
      await page.locator(`[data-character="${sid}"]`).click({ force: true });
      await step(1500);
      cards.push((await page.locator('[data-agent-card]').innerText()).replace(/\n/g, ' '));
    }
    await shot('12-office-agent');
    const final = (await Promise.all(made.map(get)));
    const limited = final.some((s) => /usage limit|rate.?limit|quota/i.test(s.attempts.at(-1).output ?? ''));
    // 18
    check('step 18: the server ends with completed, cancelled, completed', !limited && J(final.map((s) => s.status)) === J(['completed', 'cancelled', 'completed']), J(final.map((s) => s.status)));
    check('step 18: the Office says the same of each', /selesai/i.test(cards[0]) && /batal/i.test(cards[1]) && /selesai/i.test(cards[2]), J(cards.map((c) => c.slice(0, 120))));
    const stops = [];
    for (const sid of made) stops.push(((await api('GET', `/sessions/${sid}/commands`)).body.commands).filter((c) => c.type === 'session.stop'));
    check('ledger: one stop, on the second session and its attempt', J(stops.map((s) => s.length)) === '[0,1,0]' && stops[1][0].attempt_id === attempt, J(stops.map((s) => s.length)));
    const ids = final.flatMap((s) => s.attempts.map((a) => a.attempt_id));
    check('attempts: four, each of its own session', ids.length === 4 && new Set(ids).size === 4 && final.map((s) => s.attempts.length).join() === '2,1,1', J(final.map((s) => s.attempts.length)));
    check('spawns: one process for each attempt', spawns() === 4, String(spawns()));
    // The answer may arrive in several pieces: put them together before reading it.
    const words = (attempt) => (attempt.output ?? '').split('\n').map((l) => { try { const e = JSON.parse(l); return e.type === 'session.text.delta' ? e.data.delta : ''; } catch { return ''; } }).join('');
    const said = { more: words(o.attempts[1]), three: words(t.attempts[0]), two: file('two.txt') };
    console.log(`ANSWERS ${J(said).slice(0, 300)}`);
    check('each instruction is in its own session', o.attempts[1].prompt === P.more && t.attempts[0].prompt === P.three);
    if (REAL) {
      check('each answer is in its own session', /EMPAT/.test(said.more) && /TIGA/.test(said.three) && !/TIGA/.test(said.more) && !/EMPAT/.test(said.three), J(said));
      check('the stopped command never wrote its file', said.two === '-', said.two);
    }
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
  } catch (e) {
    check('script', false, String(e).slice(0, 900));
    await page.screenshot({ path: `${OUT}/final-99-trouble.png` }).catch(() => {});
  }
  clearInterval(recorder);
  await sleep(800);
  fs.writeFileSync(`${frames}/times.json`, J(times));
  await ui.browser.close();
  console.log(`${count - bad} of ${count} checks passed (${REAL ? 'real OpenCode' : 'fixture runtime'})`);
  process.exit(bad ? 1 : 0);
})();
