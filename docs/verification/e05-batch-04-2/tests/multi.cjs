// Batch 4.2 (the 4.1 checks, and the dense card, the side summaries and the phone bar): the Multi-Agent workspace in a real Chrome with the built UI. The server is answered by
// the test itself, so everything here is a fixture: it is no evidence about a real runtime.
// usage: npm run build && SHOTS=<dir> NODE_PATH=<with playwright-core and axe-core> node multi.cjs
const h = require('../../e05-batch-02-1/tests/harness.cjs');
const { comms, fixtures, make, say } = require('../../e05-batch-03-1/tests/comms-harness.cjs');
const { sleep, life } = h;

let bad = 0;
const ok = (n, pass, d = '') => { if (!pass) bad++; console.log(`${pass ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const shot = (page, name) => page.screenshot({ path: `${process.env.SHOTS}/${name}.png` });
const KEY = (who) => `ahq.multi.v1.${who}`;

/** `n` sessions in all: the eight of the fixtures, then finished and queued ones. */
function crowd(n) {
  const state = fixtures();
  for (let i = 9; i <= n; i++) {
    state.all[`more${i}`] = make(i, { events: [say(`x${i}`, `Pekerjaan ${i} selesai.`)], over: i % 7 === 0 ? { workspace_name: 'proyek-pembayaran' } : {} });
  }
  return state;
}

const stored = (page, who = 'owner') => page.evaluate((k) => JSON.parse(localStorage.getItem(k) ?? 'null'), KEY(who));
const panelIds = (page) => page.$$eval('[data-panel]', (els) => els.filter((e) => e.checkVisibility({ visibilityProperty: true })).map((e) => [Number(e.dataset.panel), e.dataset.panelSession ?? null]));
const boxes = (page) => page.$$eval('[data-panel]', (els) => els.filter((e) => e.checkVisibility({ visibilityProperty: true })).map((e) => { const r = e.getBoundingClientRect(); return { at: Number(e.dataset.panel), x: r.x, y: r.y, w: r.width, h: r.height }; }));
const panel = (page, i) => page.locator(`[data-panel="${i}"]`);
const talk = (page, i) => panel(page, i).locator('[data-conversation]');
const openMulti = async (page) => {
  await page.getByRole('tab', { name: /Multi/ }).first().click();
  await page.waitForSelector('[data-multi]');
};

async function open(browser, { state = crowd(10), viewport, who = 'owner', layout } = {}) {
  const ui = await comms(browser, { scale: 1, state, ...(viewport ? { viewport } : {}) });
  await ui.start();
  if (layout) {
    await ui.page.evaluate(([k, v]) => localStorage.setItem(k, v), [KEY(who), JSON.stringify(layout)]);
    await ui.page.reload();
    await ui.page.waitForSelector('select[aria-label=Workspace]');
  }
  await openMulti(ui.page);
  await sleep(900);
  return ui;
}

const choose = async (page, i, id) => {
  if (!(await page.locator('[data-session-picker]').count())) {
    const empty = panel(page, i).getByRole('button', { name: /Pilih sesi/ });
    if (await empty.count()) await empty.click();
    else {
      await panel(page, i).getByRole('button', { name: 'Pilihan panel' }).click();
      await page.getByRole('button', { name: 'Ganti sesi' }).click();
    }
  }
  await page.locator(`[data-pick="${id}"]`).click();
  await sleep(350);
};

const scenarios = {
  async empty(browser) {
    const ui = await open(browser, { state: { all: {}, items: [] } });
    const { page } = ui;
    ok('empty: says there is no session', /Belum ada sesi/.test(await page.locator('[data-empty-state]').innerText()));
    ok('empty: two empty panels in split', (await page.locator('[data-panel][data-empty]').count()) === 2);
    await shot(page, '02-empty');
    await panel(page, 0).getByRole('button', { name: /Pilih sesi/ }).click();
    ok('empty: the picker says so too', /Belum ada sesi/.test(await page.locator('[data-session-picker]').innerText()));
    await page.keyboard.press('Escape');
    ok('empty: Escape closes the picker', (await page.locator('[data-session-picker]').count()) === 0);
    ok('empty: no page error', ui.errors.length === 0, ui.errors.join(' | '));
    await ui.context.close();
  },

  async layouts(browser) {
    const ui = await open(browser);
    const { page } = ui;
    const id = Object.fromEntries(Object.entries(ui.state.all).map(([k, v]) => [k, v.summary.id]));
    await choose(page, 0, id.running);
    ok('one session: the other panel stays empty', (await page.locator('[data-panel][data-empty]').count()) === 1);
    await choose(page, 1, id.finished);
    let b = await boxes(page);
    ok('split: two panels of equal width', b.length === 2 && Math.abs(b[0].w - b[1].w) <= 2, JSON.stringify(b.map((x) => x.w)));
    ok('split: each has its own conversation', (await talk(page, 0).count()) === 1 && (await talk(page, 1).count()) === 1);
    const live = await page.locator('[data-panel] header').filter({ hasText: 'LIVE' }).count();
    ok('split: only the running one says LIVE', live === 1, String(live));
    await shot(page, '03-split');

    const sep = page.getByRole('separator', { name: 'Pembatas panel' });
    const s = await sep.boundingBox();
    await page.mouse.move(s.x + s.width / 2, s.y + 60);
    await page.mouse.down();
    await page.mouse.move(s.x + 200, s.y + 60, { steps: 5 });
    await page.mouse.up();
    await sleep(200);
    b = await boxes(page);
    ok('split: the divider can be dragged', b[0].w > b[1].w + 250, JSON.stringify(b.map((x) => Math.round(x.w))));
    await sep.focus();
    const before = (await stored(page)).ratio;
    await page.keyboard.press('ArrowLeft');
    ok('split: the divider answers the arrow keys', (await stored(page)).ratio < before);
    await page.getByRole('button', { name: 'Tukar posisi panel' }).click();
    ok('split: the two change places', JSON.stringify((await panelIds(page)).map((p) => p[1])) === JSON.stringify([id.finished, id.running]));

    await page.getByRole('button', { name: 'Grid', exact: true }).click();
    ok('grid: what was open stays where it was', JSON.stringify((await panelIds(page)).map((p) => p[1])) === JSON.stringify([id.finished, id.running, null, null]));
    await choose(page, 2, id.asking);
    await choose(page, 3, id.longTalk);
    await sleep(900);
    b = await boxes(page);
    ok('grid: four panels, two by two', b.length === 4 && new Set(b.map((x) => Math.round(x.x))).size === 2 && new Set(b.map((x) => Math.round(x.y))).size === 2);
    ok('grid: each is large enough to read', b.every((x) => x.w >= 480 && x.h >= 300), JSON.stringify(b.map((x) => [Math.round(x.w), Math.round(x.h)])));
    await shot(page, '04-grid');

    // The same session cannot be in two places.
    await panel(page, 0).getByRole('button', { name: 'Pilihan panel' }).click();
    await page.getByRole('button', { name: 'Ganti sesi' }).click();
    await page.locator(`[data-pick="${id.asking}"]`).click();
    await sleep(300);
    const now = (await panelIds(page)).map((p) => p[1]);
    ok('no session twice: it moves, the two change places', new Set(now).size === 4 && now[0] === id.asking && now[2] === id.finished, JSON.stringify(now));

    await panel(page, 1).getByRole('button', { name: 'Perbesar panel' }).click();
    b = await boxes(page);
    ok('enlarge: one panel fills the area', b.length === 1 && b[0].w > 1300, JSON.stringify(b.map((x) => Math.round(x.w))));
    await shot(page, '09-enlarged');
    await page.keyboard.press('Escape');
    ok('enlarge: Escape brings the arrangement back', JSON.stringify((await panelIds(page)).map((p) => p[1])) === JSON.stringify(now));

    await page.getByRole('button', { name: 'Focus', exact: true }).click();
    await sleep(500);
    b = await boxes(page);
    const main = b.reduce((a, x) => (x.w > a.w ? x : a));
    const share = main.w / 1440;
    ok('focus: the main panel takes 65 to 70 percent', share >= 0.64 && share <= 0.70, share.toFixed(3));
    ok('focus: three short panels at the right', b.filter((x) => x.x > main.x + main.w).length === 3);
    ok('focus: the active panel is the main one', main.at === 1);
    const briefs = await page.locator('[data-panel-brief]').allInnerTexts();
    ok('focus: side panels summarise: work, latest, time', briefs.length === 3 && briefs.every((t) => /PEKERJAAN/i.test(t) && /TERBARU/i.test(t) && /status berubah \d/.test(t)));
    ok('focus: no raw Markdown and no conversation in a side panel', briefs.every((t) => !/```|\*\*|^#|\|---/m.test(t)) && (await page.locator('[data-panel] [data-conversation]').count()) === 1);
    await shot(page, '05-focus');
    await panel(page, 3).getByRole('button', { name: /Jadikan .* panel utama/ }).click();
    await sleep(500);
    b = await boxes(page);
    ok('focus: the chosen side panel becomes the main one', b.reduce((a, x) => (x.w > a.w ? x : a)).at === 3);
    ok('focus: nobody changed places', JSON.stringify((await stored(page)).slots) === JSON.stringify(now));

    await panel(page, 3).getByRole('button', { name: 'Keluarkan dari panel' }).click();
    ok('remove: the panel is empty', (await panel(page, 3).getAttribute('data-empty')) !== null);
    ok('layout work sends nothing to the server', ui.posts.length === 0, JSON.stringify(ui.posts));
    ok('layouts: no page error', ui.errors.length === 0, ui.errors.join(' | '));
    await ui.context.close();
  },

  async picker(browser) {
    const ui = await open(browser, { state: crowd(50) });
    const { page } = ui;
    await page.getByRole('button', { name: 'Pilih sesi', exact: true }).click();
    const dialog = page.locator('[data-session-picker]');
    ok('picker: fifty sessions are offered', (await dialog.locator('[data-pick]').count()) === 50);
    ok('picker: the focus starts in the search field', await page.evaluate(() => document.activeElement?.type === 'search'));
    await shot(page, '06-picker');
    await dialog.getByRole('button', { name: /^Perlu Anda/ }).click();
    ok('picker: filter for what needs attention', (await dialog.locator('[data-pick]').count()) === 1);
    await dialog.getByRole('button', { name: /^Aktif & antre/ }).click();
    const active = await dialog.locator('[data-pick]').count();
    ok('picker: filter for running and queued', active === 2, String(active));
    await dialog.getByRole('button', { name: /^Semua/ }).click();
    await dialog.getByRole('searchbox').fill('proyek-pembayaran');
    const byWs = await dialog.locator('[data-pick]').count();
    ok('picker: search by workspace', byWs > 0 && byWs < 10, String(byWs));
    await dialog.getByRole('searchbox').fill('tidak ada sama sekali');
    ok('picker: says when nothing matches', /Tidak ada sesi yang cocok/.test(await dialog.innerText()));
    for (let i = 0; i < 12; i++) await page.keyboard.press('Tab');
    ok('picker: Tab stays in the dialog', await page.evaluate(() => Boolean(document.activeElement?.closest('[data-session-picker]'))));
    await page.keyboard.press('Escape');
    ok('picker: the focus returns to its button', /Pilih sesi/.test(await page.evaluate(() => document.activeElement?.textContent ?? '')));
    ok('picker: closing changes nothing', (await stored(page)).slots.every((s) => s === null) && ui.posts.length === 0);

    await ui.context.close();
  },

  async states(browser) {
    const state = crowd(10);
    const id = Object.fromEntries(Object.entries(state.all).map(([k, v]) => [k, v.summary.id]));
    const ui = await open(browser, { state, layout: { mode: 'grid', slots: [id.asking, id.waiting, id.failed, id.unsure], active: 0, ratio: 0.5 } });
    const { page } = ui;
    const status = async (i) => panel(page, i).locator('[data-panel-status]').innerText();
    const got = [await status(0), await status(1), await status(2), await status(3)];
    ok('states: permission, queue, failure or quota, not proven', /izin/i.test(got[0]) && /ntre/i.test(got[1]) && /(Gagal|Kuota)/.test(got[2]) && /(Belum pasti|belum)/i.test(got[3]), JSON.stringify(got));
    ok('states: own position in the queue', /Posisi dalam antrean Anda: 7/.test(await panel(page, 1).innerText()));
    ok('states: the request is counted in the header', (await panel(page, 0).locator('[data-panel-attention]').count()) === 1);
    ok('dense card: kind, target and a summary; a change cannot be approved unread', (await panel(page, 0).getByRole('button', { name: 'Izinkan sekali' }).count()) === 0 && (await panel(page, 0).getByRole('button', { name: 'Tolak' }).count()) === 1 && /edit/i.test(await panel(page, 0).locator('[data-request-id]').innerText()) && (await panel(page, 0).locator('[data-permission-target]').innerText()).includes('src/session.ts') && /\+1 baris/.test(await panel(page, 0).locator('[data-permission-summary]').innerText()));
    ok('dense card: no scroll area inside the card', await panel(page, 0).locator('[data-request-id]').evaluate((c) => [...c.querySelectorAll('*')].every((e) => !/(auto|scroll)/.test(getComputedStyle(e).overflowY))));
    await panel(page, 0).getByRole('button', { name: 'Baca & putuskan' }).click();
    const win = page.locator('[data-permission-window]');
    const whole = await win.innerText();
    ok('full view: the whole change, who asks, and both decisions', /no request/.test(whole) && /OpenCode 02/.test(whole) && (await win.getByRole('button', { name: 'Izinkan sekali' }).count()) === 1 && (await win.getByRole('button', { name: 'Tolak' }).count()) === 1);
    ok('full view: the focus is on the text, not on a decision', await page.evaluate(() => document.activeElement?.hasAttribute('data-permission-body')));
    await shot(page, '02-permission-full');
    await page.keyboard.press('Escape');
    ok('full view: Escape closes it and nothing is sent', (await win.count()) === 0 && ui.posts.length === 0);
    ok('states: no internal id in any header', !(await page.$$eval('[data-panel] header', (els) => els.map((e) => e.textContent).join(' '))).match(/ses_[0-9a-f]{8}|x-ses_|per_fixture/));
    ok('states: nothing says LIVE', (await page.locator('[data-panel] header', { hasText: 'LIVE' }).count()) === 0);
    await shot(page, '07-permission');

    // The server goes away: what is on screen is old and says so.
    ui.state.down = true;
    ui.drop();
    await page.waitForSelector('[data-panel-connection="Terputus"]', { timeout: 30000 });
    await sleep(500);
    ok('disconnected: every panel says so', (await page.locator('[data-panel-connection="Terputus"]').count()) === 4);
    ok('disconnected: old data is marked old', (await page.locator('[data-panel] header', { hasText: 'DATA LAMA' }).count()) === 4);
    await shot(page, '08-disconnected');
    await ui.context.close();
  },

  async independence(browser) {
    const state = crowd(10);
    const id = Object.fromEntries(Object.entries(state.all).map(([k, v]) => [k, v.summary.id]));
    const ui = await open(browser, { state, layout: { mode: 'split', slots: [id.longTalk, id.running, null, null], active: 0, ratio: 0.5 } });
    const { page } = ui;
    const top = (i) => talk(page, i).evaluate((e) => Math.round(e.scrollTop));
    await talk(page, 0).evaluate((e) => { e.scrollTop = 120; e.dispatchEvent(new Event('scroll')); });
    await sleep(300);
    await talk(page, 1).click({ position: { x: 20, y: 20 } });
    await sleep(300);
    ok('scroll: choosing another panel moves nothing', (await top(0)) === 120, String(await top(0)));
    ok('active: the chosen panel is marked', (await panel(page, 1).getAttribute('data-active')) !== null && (await panel(page, 0).getAttribute('data-active')) === null);
    ok('running: it says why no instruction can be sent', (await panel(page, 1).locator('[data-send-block]').count()) === 1);
    const focused = await page.evaluate(() => document.activeElement?.closest('[data-panel]')?.getAttribute('data-panel') ?? '');
    await page.keyboard.press('Alt+1');
    await sleep(300);
    ok('keyboard: Alt+1 goes to the first panel', (await panel(page, 0).getAttribute('data-active')) !== null, `before ${focused}`);
    const held = await page.evaluate(() => document.activeElement?.closest('[data-panel]')?.getAttribute('data-panel'));
    ok('new activity: nothing is marked new for being loaded', (await page.locator('[data-new]').count()) === 0);
    ui.stream(ui.state.all.running, say('r9', 'Uji selesai, semua lulus.'));
    await sleep(900);
    ok('new activity: focus is not taken', (await page.evaluate(() => document.activeElement?.closest('[data-panel]')?.getAttribute('data-panel'))) === held && (await panel(page, 0).getAttribute('data-active')) !== null);
    ok('new activity: the other panel is marked new', (await panel(page, 1).locator('[data-new]').count()) === 1);
    ok('new activity: it is shown live', /semua lulus/.test(await talk(page, 1).innerText()));
    ok('new activity: the first panel did not move', (await top(0)) === 120, String(await top(0)));
    await shot(page, '10-long-conversation');
    await ui.context.close();
  },

  async keeping(browser) {
    const state = crowd(10);
    state.all.finished = make(5, { turns: 2, events: [say('z1', 'KATA-KHUSUS-SESI-LIMA')] });
    const id = Object.fromEntries(Object.entries(state.all).map(([k, v]) => [k, v.summary.id]));
    const layout = { mode: 'focus', slots: [id.running, id.finished, id.asking, null], active: 1, ratio: 0.6 };
    const ui = await open(browser, { state, layout });
    const { page } = ui;
    const again = async () => { await page.reload(); await page.waitForSelector('[data-multi]'); await sleep(1200); };
    await again();
    ok('reload: mode, sessions, order, active and divider are back', JSON.stringify(await stored(page)) === JSON.stringify(layout), JSON.stringify(await stored(page)));
    ok('reload: and shown', (await page.getAttribute('[data-multi]', 'data-mode')) === 'focus' && (await panel(page, 1).getAttribute('data-active')) !== null);
    const raw = await page.evaluate((k) => localStorage.getItem(k), KEY('owner'));
    ok('preferences hold ids and view settings only', Object.keys(JSON.parse(raw)).join() === 'mode,slots,active,ratio' && !/Pekerjaan|Uji|session\.ts/.test(raw), raw);

    // Another account in the same browser gets its own arrangement.
    ui.state.principal = 'budi';
    await again();
    await sleep(800);
    ok('account change: nothing of the earlier arrangement', (await page.locator('[data-panel-session]').count()) === 0);
    ui.state.principal = 'owner';
    await page.reload();
    await page.waitForSelector('select[aria-label=Workspace]');
    await openMulti(page);
    await sleep(1200);
    ok('account change: the own arrangement is back', (await page.locator('[data-panel-session]').count()) === 3);

    // A session that may no longer be read leaves an empty panel and no old words.
    delete ui.state.all.finished;
    ui.state.items = ui.state.items.filter((i) => i.session_id !== id.finished);
    await again();
    await page.waitForSelector('[data-panel="1"][data-empty]', { timeout: 15000 }).catch(() => {});
    ok('no access: the panel is empty', (await panel(page, 1).getAttribute('data-empty')) !== null);
    ok('no access: nothing old is shown', !/KATA-KHUSUS-SESI-LIMA/.test(await page.locator('[data-multi]').innerText()));
    ok('no access: and it is forgotten', (await stored(page)).slots[1] === null);

    // The same while the page is open.
    delete ui.state.all.running;
    ui.publish();
    await page.waitForSelector('[data-panel="0"][data-empty]', { timeout: 30000 }).catch(() => {});
    ok('no access while open: the panel empties', (await panel(page, 0).getAttribute('data-empty')) !== null);

    ui.state.loggedOut = true;
    await page.reload();
    await page.waitForSelector('input[type=password]');
    ok('signed out: no panel is shown', (await page.locator('[data-panel]').count()) === 0);
    await ui.context.close();
  },

  async travel(browser) {
    const state = crowd(10);
    const id = Object.fromEntries(Object.entries(state.all).map(([k, v]) => [k, v.summary.id]));
    state.all.finished.detail.lifecycle = state.all.finished.summary.lifecycle = {
      ...life('ended'), actions: { stop: { available: false, reason: null }, send_message: { available: true, reason: null }, answer_permission: { available: false, reason: null } },
    };
    const ui = await open(browser, { state, layout: { mode: 'split', slots: [id.finished, id.running, null, null], active: 0, ratio: 0.5 } });
    const { page } = ui;
    const box = (i) => panel(page, i).locator('textarea');
    if (await box(0).isEditable()) {
      await box(0).fill('tambahkan uji batas');
      await panel(page, 1).locator('header h3').click();
      ok('drafts: the other panel does not take the words', (await box(1).count()) === 0);
      await panel(page, 0).locator('header h3').click();
      ok('drafts: they are still in their panel', (await box(0).inputValue()) === 'tambahkan uji batas');
      await box(0).press('Enter');
      await sleep(800);
      ok('send: it goes to the session of its panel', ui.posts.length === 1 && ui.posts[0].path.includes(id.finished), JSON.stringify(ui.posts.map((p) => p.path)));
    } else ok('drafts: the composer of a session that can take an instruction is open', false);

    await panel(page, 0).getByRole('button', { name: 'Pilihan panel' }).click();
    await page.getByRole('button', { name: 'Buka di Comms' }).click();
    await sleep(700);
    ok('comms: the full session is opened', (await page.locator('[data-multi]').count()) === 0 && /Uji untuk kasus itu lulus/.test(await page.locator('[data-conversation]').first().innerText()));
    await openMulti(page);
    ok('comms: back in Multi the arrangement is as before', JSON.stringify((await panelIds(page)).map((p) => p[1])) === JSON.stringify([id.finished, id.running]));
    await panel(page, 1).getByRole('button', { name: 'Pilihan panel' }).click();
    await page.getByRole('button', { name: 'Lihat di Office' }).click();
    await page.waitForSelector('[data-character]');
    await sleep(900);
    const picked = await page.locator(`[data-character="${id.running}"]`).count();
    ok('office: its agent is there and selected', picked === 1 && (await page.locator(`[data-character="${id.running}"]`).evaluate((e) => e.getAttribute('aria-pressed') === 'true' || e.getAttribute('data-selected') !== null || /dipilih/.test(e.getAttribute('aria-label') ?? ''))));
    await openMulti(page);

    // A request of a session that is in no panel is offered, not forced.
    const askingName = 'OpenCode 02';
    await page.getByRole('button', { name: /Needs you/ }).first().click();
    await sleep(500);
    await page.getByText('Izin untuk mengubah berkas').first().click().catch(() => page.getByRole('button', { name: new RegExp(askingName) }).first().click());
    await sleep(600);
    ok('attention: a session in no panel is offered', (await page.locator('[data-offered]').count()) === 1);
    ok('attention: and the panels are unchanged', JSON.stringify((await panelIds(page)).map((p) => p[1])) === JSON.stringify([id.finished, id.running]));
    await page.locator('[data-offered]').getByRole('button', { name: 'Tampilkan' }).click();
    await sleep(700);
    ok('attention: shown when asked', (await panelIds(page)).some((p) => p[1] === id.asking), JSON.stringify(await panelIds(page)));
    await ui.context.close();
  },

  async responsive(browser) {
    for (const [width, height] of [[1920, 1080], [1440, 900], [1280, 800], [1024, 768], [768, 1024], [390, 844]]) {
      const state = crowd(10);
      state.profile = { agent_id: 'a', display_name: 'Agen Rekonsiliasi Pembayaran Lintas Wilayah Timur', revision: 1 };
      for (const s of Object.values(state.all)) s.summary.workspace_name = s.detail.workspace_name = 'monorepo-layanan-pembayaran-dan-penagihan-pelanggan';
      const long = 'const hasil = ' + 'gabungkanSemuaTransaksiPelanggan.'.repeat(30) + 'selesai();';
      state.all.broken = make(8, { events: [say('k1', 'Contoh panjang:\n\n```ts\n' + long + '\n```\n\n' + 'x'.repeat(400))] });
      const id = Object.fromEntries(Object.entries(state.all).map(([k, v]) => [k, v.summary.id]));
      const ui = await open(browser, { state, viewport: { width, height }, layout: { mode: 'grid', slots: [id.broken, id.running, id.asking, id.longTalk], active: 0, ratio: 0.5 } });
      const { page } = ui;
      await sleep(600);
      const found = await page.evaluate(() => {
        const out = { page: document.documentElement.scrollWidth - innerWidth, clipped: [], overlap: [], small: [] };
        for (const p of document.querySelectorAll('[data-panel]')) {
          if (!p.checkVisibility({ visibilityProperty: true })) continue;
          const r = p.getBoundingClientRect();
          const buttons = [...p.querySelectorAll('header button')].map((b) => [b.getAttribute('aria-label'), b.getBoundingClientRect()]);
          for (const [name, b] of buttons) if (b.left < r.left - 1 || b.right > r.right + 1) out.clipped.push(name);
          for (let i = 1; i < buttons.length; i++) if (buttons[i][1].left < buttons[i - 1][1].right - 1) out.overlap.push(buttons[i][0]);
          const talk = p.querySelector('[data-conversation]');
          if (talk) out.small.push(Math.round(talk.getBoundingClientRect().height));
        }
        return out;
      });
      const count = (await boxes(page)).length;
      ok(`${width}x${height}: ${width < 900 ? 'one panel' : 'four panels'}`, count === (width < 900 ? 1 : 4), String(count));
      ok(`${width}x${height}: no sideways scroll of the page`, found.page <= 0, String(found.page));
      ok(`${width}x${height}: no header button cut off or overlapping`, found.clipped.length === 0 && found.overlap.length === 0, JSON.stringify(found));
      ok(`${width}x${height}: every conversation has room to be read`, found.small.every((x) => x >= 60), JSON.stringify(found.small));
      await shot(page, `size-${width}x${height}`);
      if (width >= 900) ok(`${width}x${height}: no dock has to be scrolled`, await page.locator('[data-dock]').evaluateAll((all) => all.every((e) => e.scrollHeight <= e.clientHeight + 1)));
      const decide = page.locator('[data-panel]').getByRole('button', { name: 'Baca & putuskan' });
      if (width >= 900) ok(`${width}x${height}: the decision is on screen without scrolling`, await decide.first().evaluate((b) => {
        const r = b.getBoundingClientRect();
        return document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) === b;
      }));
      if (width === 1024) await shot(page, '11-tablet');
      if (width === 390) {
        const top = (await panel(page, 0).boundingBox()).y;
        ok('mobile: the account line is one row and the panel starts high', (await page.getByRole('button', { name: 'Logout' }).isVisible()) === false && top < 180, String(Math.round(top)));
        await shot(page, '12-mobile');
        await page.getByRole('button', { name: 'Akun & detail' }).click();
        ok('mobile: the rest is one tap away', (await page.getByRole('button', { name: 'Logout' }).isVisible()) && /Sesi native/.test(await page.locator('body').innerText()));
        await page.getByRole('button', { name: 'Akun & detail' }).click();
        ok('mobile: a panel that asks is marked in the switcher', (await page.locator('[data-slot-attention]').count()) === 1);
        await page.getByRole('group', { name: 'Panel' }).getByRole('button').nth(2).click();
        await sleep(500);
        ok('mobile: the switcher shows another agent', (await panelIds(page))[0][1] === id.asking);
        await shot(page, '12b-mobile-permission');
      }
      await page.addScriptTag({ path: require.resolve('axe-core/axe.min.js') });
      const axe = await page.evaluate(async () => (await window.axe.run(document.querySelector('[data-multi]'), { resultTypes: ['violations'] })).violations
        .filter((v) => v.impact === 'serious' || v.impact === 'critical').map((v) => [v.id, v.nodes.length, v.nodes[0].target.join(' ')]));
      ok(`${width}x${height}: no serious accessibility finding`, axe.length === 0, JSON.stringify(axe));
      ok(`${width}x${height}: no page error`, ui.errors.length === 0, ui.errors.join(' | '));
      await ui.context.close();
    }
  },
};

(async () => {
  const browser = await h.chrome();
  const only = process.env.ONLY?.split(',');
  for (const [name, run] of Object.entries(scenarios)) {
    if (only && !only.includes(name)) continue;
    console.log(`--- ${name}`);
    try {
      await run(browser);
    } catch (e) {
      ok(`${name}: script`, false, String(e).split('\n').slice(0, 6).join(' | ').slice(0, 600));
    }
    for (const c of browser.contexts()) await c.close();
  }
  await browser.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
