// E05 batch 1 walkthrough: real Chrome -> built UI -> Control Plane -> Executor -> REAL OpenCode 2.5.1
// (empty HOME, built-in free route), one disposable workspace.
//
// What is evidence of what: the notification checks record calls of the browser Notification API in a
// real Chrome; "the tab is hidden" is simulated (headless Chrome keeps every page visible), and no
// operating system notification is seen or claimed.
const { open, sh, sleep } = require('./common.cjs');
const { execFileSync } = require('child_process');
const C = process.env.AHQ_C, OUT = process.env.SHOTS;
const J = JSON.stringify;
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };

(async () => {
  const ui = await open();
  const { page, api, needs, until, ready } = ui;
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const list = async () => (await api('GET', '/sessions')).body;
  const attention = async () => (await api('GET', '/attention')).body;
  const commands = async (sid) => (await api('GET', `/sessions/${sid}/commands`)).body.commands;
  const openItem = (sid, kind = 'permission') => attention().then((a) => a.items.find((i) => i.session_id === sid && i.kind === kind && ['OPEN', 'ACKNOWLEDGED'].includes(i.state)));
  const spawns = () => Number(sh('cat /work/state/spawn-count.txt'));
  // Two desktop sizes of the same moment.
  const shot = async (name) => {
    for (const [w, h] of [[1440, 900], [1280, 800]]) {
      await page.setViewportSize({ width: w, height: h });
      await sleep(350);
      await page.screenshot({ path: `${OUT}/${name}-${w}x${h}.png` });
      // The HUD is one row and nothing of it may fall off the right edge.
      const over = await page.evaluate(() => Math.round(Math.max(
        document.documentElement.scrollWidth,
        ...[...document.querySelectorAll('header button')].filter((e) => e.offsetParent && !e.closest('.hq-popover-enter')).map((e) => e.getBoundingClientRect().right),
      ) - window.innerWidth));
      if (over > 0) check(`${name}: nothing sticks out at ${w}`, false, `${over}px`);
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    await sleep(200);
  };
  const tab = async (re) => { await page.getByRole('tab', { name: re }).first().click(); await sleep(500); };
  const bell = () => page.getByRole('button', { name: /^Needs you \(/ }).first();
  const openNeeds = async () => { if (!(await page.getByRole('button', { name: 'Close Attention Center' }).isVisible().catch(() => false))) await bell().click(); await sleep(300); };
  const closeNeeds = async () => { await page.getByRole('button', { name: 'Close Attention Center' }).click({ timeout: 1500 }).catch(() => {}); await sleep(200); };
  const saved = () => page.evaluate(() => JSON.parse(sessionStorage.getItem('ahq.ui.v1') || '{}'));
  const setHidden = (hidden) => page.evaluate((h) => Object.defineProperty(document, 'hidden', { configurable: true, get: () => h }), hidden);
  const notes = () => page.evaluate(() => window.__notes.map(({ title, body, tag }) => ({ title, body, tag })));
  const tool = (c) => {
    const [, word, file] = c.match(/^echo (\w+) > (\S+)$/);
    return process.env.FAKE
      ? `ASK Create ${file} containing exactly ${word}.`
      : `Use the shell tool to run exactly this command and nothing else: ${c}`;
  };
  const runtime = process.env.FAKE ? '[f]ake-oc-server' : '[/]bin2/opencode';
  if (process.env.FAKE) console.log('FAKE RUNTIME: product flow only, not evidence about OpenCode');
  try {
    await ui.signIn();
    check('1 Agent HQ opened', true);
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    await sleep(800);
    const text = await page.evaluate(() => document.body.innerText);
    check('T10 an empty LIVE workspace shows no example data', (await list()).sessions.length === 0 && !/agent-hq #9ab1|Claude · agent-hq|EIFS/.test(text));
    await openNeeds();
    await page.getByRole('button', { name: 'Aktifkan notifikasi' }).click();
    await page.getByRole('button', { name: 'Notifikasi aktif' }).waitFor({ timeout: 5000 });
    check('notifications turned on by the user', true);
    await closeNeeds();
    await tab(/Office/);
    await shot('01-office-before');

    const ids = [];
    const create = async (prompt, tag) => {
      const made = await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: tag });
      if (![200, 201, 202].includes(made.status)) throw new Error('create ' + made.status);
      ids.push(made.body.id);
      return made.body.id;
    };
    // The tab is elsewhere when the runtime asks.
    await setHidden(true);
    const one = await create(tool('echo ONE > one.txt'), 'e05-walk-0001');
    const two = await create(tool('echo TWO > two.txt'), 'e05-walk-0002');
    const three = await create(tool('echo THREE > three.txt'), 'e05-walk-0003');
    check('2 several sessions, one running, two waiting', (await get(two)).status === 'queued' && (await get(three)).status === 'queued');
    await needs(1, 120000);
    check('7-8 a native permission shows in the HUD without opening the session', true);
    const first = await openItem(one);
    await shot('02-office-attention');
    await until('notified', async () => (await notes()).length === 1, 5000, 100);
    const [note] = await notes();
    check('9-10 T19 one notification while the tab is hidden (API call, not the OS)', note.tag === first.id && note.body.includes('e07-ws') && !note.body.includes('echo'), J(note));
    await setHidden(false);
    await page.evaluate(() => window.__notes[0].ref.onclick());
    await until('opened', async () => (await saved()).sessionId === one, 5000, 100);
    check('T20 clicking the notification opens the session that asks', true);

    await openNeeds();
    await shot('03-needs-you-open');
    const card = () => page.locator(`[data-attention-id="${first.id}"]`).first();
    await card().getByRole('button', { name: 'Sudah saya lihat' }).click();
    await until('acknowledged', async () => (await attention()).items.find((i) => i.id === first.id)?.state === 'ACKNOWLEDGED', 10000);
    await sleep(2500);
    check('T15 "Sudah saya lihat" does not answer the permission', (await get(one)).status === 'running' && (await commands(one)).every((c) => c.type !== 'session.permission') && !sh('ls /work/ws/e07-ws').includes('one.txt'));
    await needs(1, 5000);
    await closeNeeds();

    // Select the agent in Office, then walk through the modes.
    await tab(/Office/);
    await page.getByRole('button', { name: /^Sesi runtime/ }).click();
    await page.locator(`header button`).filter({ hasText: one.slice(0, 8) }).first().click();
    await sleep(800);
    const chosen = [(await saved()).sessionId];
    await tab(/Communication/);
    await page.getByRole('button', { name: 'Izinkan sekali' }).first().waitFor({ timeout: 30000 });
    chosen.push((await saved()).sessionId);
    const box = page.locator('textarea[placeholder^="Message "]');
    const typed = 'draf yang belum dikirim';
    const canType = (await box.count()) > 0 && (await box.first().isEnabled());
    if (canType) await box.first().fill(typed);
    await shot('04-communication-permission');
    await tab(/Multi-Agent/);
    await page.getByText('Add Session to Workspace').first().click();
    await page.locator('button').filter({ hasText: `Session ${one.slice(0, 8)}` }).first().click();
    await sleep(1500);
    chosen.push((await saved()).sessionId);
    check('3-6 T01 T04 the same session in Office, Communication and Multi-Agent', chosen.every((s) => s === one), J(chosen.map((s) => s.slice(0, 8))));
    await shot('06-multi-agent');
    await tab(/Communication/);
    if (canType) check('T04 what was typed is still there', (await box.first().inputValue()) === typed);
    else check('T04 composer is closed while the instruction runs (nothing to lose)', true);
    check('T03 changing modes started nothing', spawns() === 1, String(spawns()));
    check('one stream, no doubled subscription', await page.evaluate(() => window.__sockets.filter((s) => s.readyState === 1).length) === 1);

    const approve = page.getByRole('button', { name: 'Izinkan sekali' }).first();
    const t0 = Date.now();
    await approve.dblclick();
    await needs(0, 60000);
    const cleared = Date.now() - t0;
    await until('one done', async () => (await get(one)).status === 'completed');
    const decided = (await commands(one)).filter((c) => c.type === 'session.permission');
    check('11-13 T16 one decision reached the runtime, double click included', decided.length === 1 && sh('cat /work/ws/e07-ws/one.txt') === 'ONE', `${decided.length} command, HUD back to 0 after ${cleared} ms`);
    check('T17 the answered request left the active list', !(await openItem(one)));
    await shot('05-after-answer');

    // The second one: its runtime dies while it asks. A failure that needs a human, and nothing else.
    await needs(1, 120000);
    await until('second asks', () => openItem(two));
    sh(`pkill -9 -f '${runtime}' || true`);
    const failure = await until('failure', () => openItem(two, 'failure'), 90000);
    await openNeeds();
    const failed = page.locator(`[data-attention-id="${failure.id}"]`).first();
    await failed.waitFor({ timeout: 15000 });
    await shot('08-failure-in-needs-you');
    check('T13 T18 the dead request is gone and the failure says what is known', !(await openItem(two)) && (await get(two)).status !== 'completed', J([(await get(two)).status, failure.reason]));
    const was = (await saved()).sessionId;
    await failed.getByRole('button', { name: /^Buka sesi/ }).click();
    await until('jumped', async () => (await saved()).sessionId === two, 5000, 100).catch(() => {});
    check('T14 the Needs You item opens the session it belongs to', was !== two && (await saved()).sessionId === two, J([was?.slice(0, 8), two.slice(0, 8)]));
    await openNeeds();
    await failed.getByRole('button', { name: 'Tandai sudah ditangani' }).click();
    await until('dismissed', async () => !(await openItem(two, 'failure')), 15000);
    check('"Tandai sudah ditangani" closes the failure, not the session', (await get(two)).status !== 'completed' && !sh('ls /work/ws/e07-ws').includes('two.txt'));
    await closeNeeds();

    // The third: rejected from Needs You.
    const third = await until('third asks', () => openItem(three), 150000);
    await openNeeds();
    await page.locator(`[data-attention-id="${third.id}"]`).first().getByRole('button', { name: 'Tolak' }).click();
    await until('rejected', async () => !(await openItem(three)), 30000);
    await closeNeeds();
    await until('third over', async () => ['completed', 'failed', 'cancelled'].includes((await get(three)).status));
    check('reject closes the request and the command does not run', !sh('ls /work/ws/e07-ws').includes('three.txt'));

    await tab(/Office/);
    const before = { tab: await saved(), counts: (await list()).counts };
    await page.reload(); await ready();
    await page.getByText(`Sesi native: ${ids.length}`).waitFor({ timeout: 30000 });
    const after = await saved();
    check('14 T05 after a reload the same session, mode and state', after.sessionId === before.tab.sessionId && after.tab === before.tab.tab && J((await list()).counts) === J(before.counts) && spawns() === 3, J((await list()).counts));

    // The Control Plane goes away: what is shown is marked as old, then comes back.
    sh("kill $(pgrep -f '^/bin2/agent-hq-server'); true");
    await page.getByText('DATA LAMA').first().waitFor({ timeout: 20000 });
    // Long enough for several reconnect attempts and the sign-in check that follows them.
    await sleep(6000);
    check('15 a lost connection is said, not hidden', (await page.getByText('DATA LAMA').count()) > 0);
    check('T04 T08 the outage neither signs the user out nor drops the mode', (await page.locator('input[type=password]').count()) === 0 && (await saved()).sessionId === after.sessionId);
    await shot('07-reconnect');
    execFileSync('docker', ['exec', '-d', C, 'bash', '/work/cp.sh']);
    await until('back', async () => (await page.getByText('DATA LAMA').count()) === 0, 60000);
    const listed = await list();
    const hud = await page.locator('[aria-label$="gangguan"]').first().getAttribute('aria-label');
    const want = `${listed.counts.working} bekerja, ${listed.counts.queued} mengantre, ${listed.counts.disturbed} gangguan`;
    await needs(listed.counts.needs_you, 30000);
    check('16 T08 T11 after reconnecting the HUD matches the server', hud === want, `${hud} | ${want} | needs ${listed.counts.needs_you}`);
    for (const re of [/Office/, /Communication/, /Multi-Agent/]) await tab(re);
    await shot('09-multi-agent-final');
    check('still three native runs, none extra', spawns() === 3);
    // The login ends elsewhere (same cookie): the page must not keep that account's work on screen.
    await api('POST', '/auth/logout');
    await page.locator('input[type=password]').waitFor({ timeout: 30000 });
    const left = await page.evaluate(() => document.body.innerText);
    check('a login that ends leaves nothing of it on screen', !ids.some((i) => left.includes(i.slice(0, 8))) && (await page.evaluate(() => window.__sockets.filter((s) => s.readyState === 1).length)) === 0);
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
  } catch (e) {
    check('script', false, String(e).slice(0, 900));
    await page.screenshot({ path: `${OUT}/99-trouble.png` }).catch(() => {});
  }
  await ui.browser.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
