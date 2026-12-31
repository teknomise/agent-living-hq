// E05.03 walkthrough: real Chrome -> built UI -> Control Plane -> Executor -> OpenCode 2.5.1
// (empty HOME, built-in free route), one disposable workspace, ONE native execution at a time.
// FAKE=1 RUNTIME_BIN=/bin2/fake-oc-server.py runs the same steps with the fake runtime: it shows the
// product flow and is no evidence about OpenCode.
const { open, sh, sleep } = require('./common.cjs');
const { execFileSync } = require('child_process');
const fs = require('fs');
const C = process.env.AHQ_C, OUT = process.env.SHOTS;
const J = JSON.stringify;
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready } = ui;
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const attention = async () => (await api('GET', '/attention')).body;
  const openItem = (sid) => attention().then((a) => a.items.find((i) => i.session_id === sid && i.kind === 'permission' && ['OPEN', 'ACKNOWLEDGED'].includes(i.state)));
  const spawns = () => Number(sh('cat /work/state/spawn-count.txt'));
  const fake = Boolean(process.env.FAKE);
  if (fake) console.log('FAKE RUNTIME: product flow only, not evidence about OpenCode');

  const look = () => page.evaluate(() => [...document.querySelectorAll('[data-character]')].map((e) => ({
    id: e.getAttribute('data-character'), room: e.getAttribute('data-room'), activity: e.getAttribute('data-activity'),
    motion: e.getAttribute('data-motion'), label: e.getAttribute('aria-label'), mark: Boolean(e.parentElement.querySelector('[data-attention]')),
  })));
  const character = async (sid) => (await look()).find((c) => c.id === sid);
  const arrived = () => page.waitForFunction(() => [...document.querySelectorAll('.hq-walker')].every((e) => !e.dataset.walking), null, { timeout: 20000 }).catch(() => {});
  // Every kind of activity the office showed for a session, in the order first seen.
  const trail = {};
  // Frames for the short recording.
  const frames = `${OUT}/frames`;
  fs.mkdirSync(frames, { recursive: true });
  let n = 0, busy = false, recording = true;
  const recorder = setInterval(async () => {
    if (busy || !recording) return;
    busy = true;
    try {
      for (const c of await look()) {
        const seen = (trail[c.id] ??= []);
        if (seen[seen.length - 1] !== `${c.activity}@${c.room}`) seen.push(`${c.activity}@${c.room}`);
      }
      const size = page.viewportSize();
      if (size.width === 1440) await page.screenshot({ path: `${frames}/${String(n++).padStart(5, '0')}.jpg`, type: 'jpeg', quality: 60 });
    } catch { /* between two pages */ }
    busy = false;
  }, 600);

  const shot = async (name) => {
    // No frame of the recording while the size is being changed.
    recording = false;
    while (busy) await sleep(50);
    await arrived();
    for (const [w, h] of [[1440, 900], [1280, 800]]) {
      await page.setViewportSize({ width: w, height: h });
      await sleep(350);
      await page.screenshot({ path: `${OUT}/${name}-${w}x${h}.png` });
      const over = await page.evaluate(() => Math.round(Math.max(
        document.documentElement.scrollWidth,
        ...[...document.querySelectorAll('header button, header [role=status]')].filter((e) => e.offsetParent && !e.closest('.hq-popover-enter')).map((e) => e.getBoundingClientRect().right),
      ) - window.innerWidth));
      if (over > 0) check(`T21 ${name}: nothing sticks out at ${w}`, false, `${over}px`);
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    await sleep(200);
    recording = true;
  };
  const tab = async (re) => { await page.getByRole('tab', { name: re }).first().click(); await sleep(500); };
  const task = (file, word) => fake
    ? `SLOW USE:edit ASK Create ${file} containing exactly ${word}.`
    : `Create a file named ${file} whose whole content is ${word}. Do it by running exactly this shell command and nothing else: echo ${word} > ${file}`;

  try {
    await ui.signIn();
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    await tab(/Office/);
    await sleep(800);
    check('1 the office starts empty', (await look()).length === 0 && (await api('GET', '/sessions')).body.sessions.length === 0);
    await shot('01-office-empty');

    const create = async (prompt, tag) => {
      const made = await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: tag });
      if (![200, 201, 202].includes(made.status)) throw new Error('create ' + made.status);
      return made.body.id;
    };
    const one = await create(task('one.txt', 'ONE'), 'e0503-walk-0001');
    await page.waitForSelector(`[data-character="${one}"]`, { timeout: 30000 });
    check('2-4 T01 the first session with technical work appears as a character', (await look()).length === 1, J(await character(one)));
    await shot('02-office-one-agent');
    const two = await create(task('two.txt', 'TWO'), 'e0503-walk-0002');
    const three = await create(task('three.txt', 'THREE'), 'e0503-walk-0003');
    await page.waitForFunction(() => document.querySelectorAll('[data-character]').length === 3, null, { timeout: 30000 });
    await sleep(1500);
    let all = await look();
    const by = (id) => all.find((c) => c.id === id);
    check('5-6 T02 T03 T08 one works, two wait in the waiting area', by(two).room === 'waiting' && by(three).room === 'waiting' && by(one).room !== 'waiting' && spawns() === 1, J(all.map((c) => [c.activity, c.room])));
    await shot('03-office-working-and-queued');

    const first = await until('permission', () => openItem(one), 150000);
    await page.waitForSelector(`[data-attention="${first.id}"]`, { timeout: 15000 });
    all = await look();
    check('7-8 T10 the native permission is marked on the character that asks, on no other', by(one).mark && !by(two).mark && !by(three).mark && by(one).activity === 'waiting_permission', J(by(one)));
    await shot('06-agent-permission');

    await page.mouse.move(2, 2);
    await page.locator(`[data-character="${one}"]`).hover({ force: true });
    const card = page.locator('[data-agent-card]');
    await card.waitFor({ timeout: 5000 });
    const words = await card.innerText();
    check('9 T12 the card tells of this session, without the command', words.includes('OpenCode 01') && words.includes('Menunggu izin') && words.includes('e07-ws'), words.replace(/\n/g, ' | ').slice(0, 400));
    await shot('04-agent-hover-card');
    await page.mouse.move(2, 2);
    await page.locator(`[data-character="${one}"]`).click({ force: true });
    await sleep(800);
    const chosen = () => page.evaluate(() => JSON.parse(sessionStorage.getItem('ahq.ui.v1') || '{}').sessionId);
    check('10 T13 selecting opens the panel of that session and starts nothing', (await chosen()) === one && (await page.locator(`[data-character="${one}"][aria-pressed=true]`).count()) === 1 && spawns() === 1);
    await shot('05-agent-selected');

    await page.locator(`[data-attention="${first.id}"]`).click({ force: true });
    await sleep(1500);
    check('the mark brings a permission card one can answer into view', await page.getByRole('button', { name: 'Izinkan sekali' }).first().isVisible());
    await shot('05b-permission-card-from-mark');
    await page.getByRole('button', { name: /^Needs you / }).first().click();
    await sleep(500);
    check('the mark leads to the request in Needs You', (await page.locator(`[data-attention-id="${first.id}"]`).count()) > 0);
    await shot('07-needs-you');
    await page.getByRole('button', { name: 'Close Attention Center' }).click({ timeout: 1500 }).catch(() => {});
    await page.locator(`[data-character="${one}"]`).click({ force: true });
    await page.locator('[data-agent-card]').getByRole('button', { name: 'Buka percakapan' }).click();
    const approve = page.getByRole('button', { name: 'Izinkan sekali' }).first();
    await approve.waitFor({ timeout: 30000 });
    check('11 T14 the card leads to Communication of the same session', (await chosen()) === one);
    const t0 = Date.now();
    await approve.click();
    await until('decided', async () => !(await openItem(one)), 30000, 100);
    await tab(/Office/);
    check('12-13 T11 T14 after the answer the mark is gone and the selection kept', (await page.locator(`[data-attention="${first.id}"]`).count()) === 0 && (await chosen()) === one, `${Date.now() - t0} ms`);
    all = await look();
    check('14 the character goes on', by(one) && by(one).activity !== 'waiting_permission', J(by(one)));
    await page.screenshot({ path: `${OUT}/08-agent-resumed-1440x900.png` });
    await page.setViewportSize({ width: 1280, height: 800 });
    await sleep(250);
    await page.screenshot({ path: `${OUT}/08-agent-resumed-1280x800.png` });
    await page.setViewportSize({ width: 1440, height: 900 });

    await until('one done', async () => (await get(one)).status === 'completed');
    await until('resting', async () => (await character(one))?.activity === 'completed', 20000);
    await shot('09-agent-completed');
    all = await look();
    check('15 T15 the finished one rests and is not shown as working', by(one).room === 'pantry' && by(one).motion === 'none' && sh('cat /work/ws/e07-ws/one.txt') === 'ONE', J(by(one)));

    const second = await until('second asks', () => openItem(two), 150000);
    await page.waitForSelector(`[data-attention="${second.id}"]`, { timeout: 15000 });
    all = await look();
    check('16 T06 the next one starts by itself; the third still waits', by(two).room !== 'waiting' && by(three).room === 'waiting' && spawns() === 2, J(all.map((c) => [c.activity, c.room])));

    // Reconnect: the Control Plane goes away and comes back.
    const before = J((await look()).map((c) => c.id).sort());
    sh("kill $(pgrep -f '^/bin2/agent-hq-server'); true");
    await page.getByText('DATA LAMA').first().waitFor({ timeout: 20000 });
    await sleep(1500);
    all = await look();
    check('17a T16 while the stream is down nothing moves and it says old data', all.every((c) => c.motion === 'none' && c.label.includes('Data lama')), J(all.map((c) => c.motion)));
    execFileSync('docker', ['exec', '-d', C, 'bash', '/work/cp.sh']);
    await until('back', async () => (await page.getByText('DATA LAMA').count()) === 0, 60000);
    await sleep(1500);
    check('17b T05 after the reconnect the same characters, none doubled', J((await look()).map((c) => c.id).sort()) === before && spawns() === 2);
    await sleep(1500);
    check('17b the backend mark does not stay DOWN once the stream is back', (await page.getByText('BACKEND DOWN').count()) === 0);

    // Disconnected: the Executor stops answering (SIGSTOP), then goes on.
    sh("kill -STOP $(pgrep -f '^/bin2/agent-hq-executor')");
    await until('disconnected', async () => (await character(two))?.activity === 'disconnected', 40000);
    all = await look();
    check('17c T09 a silent Executor is shown as disconnected, apart from the queue', by(two).room === 'command' && by(two).motion === 'none' && by(three).room === 'waiting', J(all.map((c) => [c.activity, c.room])));
    await shot('10-agent-disconnected');
    sh("kill -CONT $(pgrep -f '^/bin2/agent-hq-executor')");
    await until('seen again', async () => (await character(two))?.activity !== 'disconnected', 40000);
    check('the character comes back when the Executor answers', true, J(await character(two)));

    const ids = J((await look()).map((c) => c.label.split(',')[0]).sort());
    await page.reload(); await ready();
    await page.waitForSelector('[data-character]', { timeout: 30000 });
    await sleep(1000);
    check('T04 a reload keeps the identities', J((await look()).map((c) => c.label.split(',')[0]).sort()) === ids, ids);

    // Finish what waits: reject, so nothing is left running.
    for (const sid of [two, three]) {
      const item = await until('asks', () => openItem(sid), 150000);
      await api('POST', `/sessions/${sid}/permissions/${item.native_request_id}/reply`, { decision: 'reject', attempt_id: item.attempt_id });
      await until('over', async () => ['completed', 'failed', 'cancelled'].includes((await get(sid)).status));
    }
    await page.getByRole('button', { name: /close|tutup/i }).first().click({ timeout: 1000 }).catch(() => {});
    await sleep(2500);
    await shot('13-office-full-view');
    check('one native execution per session, never two at once', spawns() === 3, String(spawns()));
    // Tool activity over the whole chain. The fake runtime sends the events, so this proves the chain
    // from runtime event to character, not what OpenCode sends.
    if (fake) {
      for (const [prompt, kind, room, tag] of [['USE:read HOLD', 'reading', 'research', 'e0503-read-01'], ['USE:shell:npm test HOLD', 'test', 'operations', 'e0503-test-01']]) {
        const sid = await create(prompt, tag);
        await until(kind, async () => (await character(sid))?.activity === kind, 30000);
        // A change of room for other work waits until the work has lasted.
        await until(room, async () => (await character(sid))?.room === room, 12000).catch(() => {});
        await arrived();
        const c = await character(sid);
        check(`T07 ${kind} reaches the office from the events of the runtime`, c.room === room, J(c));
        await shot(`14-fake-activity-${kind}`);
        await api('POST', `/sessions/${sid}/cancel`, {});
        await until('stopped', async () => (await get(sid)).status === 'cancelled');
      }
    }
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
  } catch (e) {
    check('script', false, String(e).slice(0, 900));
    await page.screenshot({ path: `${OUT}/99-trouble.png` }).catch(() => {});
  }
  recording = false;
  clearInterval(recorder);
  await sleep(800);
  console.log('TRAIL ' + J(Object.fromEntries(Object.entries(trail).map(([k, v]) => [k.slice(4, 8), v]))));
  await ui.browser.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
