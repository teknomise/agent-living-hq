// The thirteen views the PM asks for, on fixture data, at 1440x900 and 1280x800. Run on the build
// before a change and on the build after it, so the two are comparable.
// usage: npm run build && NODE_PATH=<with playwright-core> SHOTS=<dir> node shots.cjs
const h = require('./harness.cjs');
const { OUT, sleep, session, queued, tool, life, attempt, item, office } = h;

const done = (i) => session(i, { status: 'completed', attempt: attempt('c' + i, 'COMPLETED'), lifecycle: life('ended') });
const gone = (i) => session(i, { lifecycle: life('running', 'disconnected') });
const asks = (i) => {
  const s = session(i, { lifecycle: life('waiting_permission'), activity: tool('writing') });
  return { ...s, attention: [{ id: `att_${s.id}_1`, kind: 'permission', state: 'OPEN' }] };
};

(async () => {
  const server = h.serve();
  const browser = await h.chrome();
  try {
    await sleep(2000);
    const ui = await office(browser);
    const { page, show } = ui;
    await ui.start();
    const settle = async () => {
      await sleep(900);
      await page.waitForFunction(() => [...document.querySelectorAll('.hq-walker')].every((e) => !e.dataset.walking), null, { timeout: 20000 }).catch(() => {});
      await sleep(400);
    };
    const shot = async (name) => {
      for (const [w, hh] of [[1440, 900], [1280, 800]]) {
        await page.setViewportSize({ width: w, height: hh });
        await sleep(500);
        await page.screenshot({ path: `${OUT}/${name}-${w}x${hh}.png` });
      }
      await page.setViewportSize({ width: 1440, height: 900 });
      await sleep(300);
    };
    // A fresh page for each view, so that nobody is still on the way from the view before.
    const view = async (name, sessions, items = []) => {
      show(sessions, items);
      await page.reload();
      await page.waitForSelector('image[href="/assets/office-floorplan-standby.png"]');
      await settle();
      await shot(name);
    };
    const usual = [session(1, { activity: tool('writing') }), queued(2), queued(3), done(4)];
    await view('02-inspector-open', usual);
    await page.getByRole('button', { name: /close inspector|tutup panel/i }).first().click({ timeout: 1500 }).catch(async () => {
      await page.locator('aside button').last().click({ timeout: 1500 }).catch(() => {});
    });
    await sleep(500);
    await shot('01-inspector-closed');
    await view('03-working-at-desk', [session(1, { activity: tool('writing') }), session(2, { activity: tool('command') })]);
    await view('04-reading', [session(1, { activity: tool('reading') }), session(5, { activity: tool('test') })]);
    await view('05-waiting-permission', [asks(1), queued(2)], [item(asks(1))]);
    await view('06-waiting-area', [1, 2, 3, 6, 7].map((i) => queued(i)));
    await view('07-pantry', [done(1), done(2), done(3)]);
    await view('08-disconnected', [gone(1), queued(2)]);
    show(usual);
    await page.reload();
    await page.waitForSelector('[data-character]');
    await settle();
    // Resizing moves the character from under the pointer: point at it again for each size.
    for (const [w, hh] of [[1440, 900], [1280, 800]]) {
      await page.mouse.move(2, 2);
      await page.setViewportSize({ width: w, height: hh });
      await sleep(600);
      await page.locator('[data-character]').nth(1).hover({ force: true });
      await page.locator('[data-agent-card]').waitFor({ timeout: 4000 });
      await sleep(300);
      await page.screenshot({ path: `${OUT}/09-hover-card-${w}x${hh}.png` });
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.mouse.move(2, 2);
    await view('10-ten-agents', h.crowd(10));
    await view('11-fifty-agents', h.crowd(50));
    show(Array.from({ length: 50 }, (_, k) => queued(k + 1)));
    await page.reload();
    await page.waitForSelector('[data-overflow]', { timeout: 8000 });
    await settle();
    await page.locator('[data-overflow]').first().click();
    await sleep(500);
    await page.screenshot({ path: `${OUT}/12-overflow-list-1440x900.png` });
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.keyboard.press('Escape');
    await sleep(600);
    await page.locator('[data-overflow]').first().click();
    await sleep(500);
    await page.screenshot({ path: `${OUT}/12-overflow-list-1280x800.png` });
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.keyboard.press('Escape');
    // Side by side: the waiting area up close.
    show(Array.from({ length: 6 }, (_, k) => queued(k + 1)));
    await page.reload();
    await page.waitForSelector('[data-character]');
    await settle();
    const boxes = await page.$$eval('[data-character]', (all) => all.map((e) => e.getBoundingClientRect()).map((r) => [r.left, r.top, r.right, r.bottom]));
    const left = Math.min(...boxes.map((b) => b[0])) - 30;
    const top = Math.min(...boxes.map((b) => b[1])) - 30;
    const clip = { x: left, y: top, width: Math.max(...boxes.map((b) => b[2])) + 30 - left, height: Math.max(...boxes.map((b) => b[3])) + 20 - top };
    const close = await h.office(browser, { scale: 3 });
    await close.start(Array.from({ length: 6 }, (_, k) => queued(k + 1)));
    await sleep(1200);
    await close.page.screenshot({ path: `${OUT}/13-character-variants-1440x900.png`, clip });
    console.log(`page errors: ${ui.errors.join(' | ') || 'none'}`);
  } catch (e) {
    console.log('NOT-OK script ' + String(e).slice(0, 700));
    process.exitCode = 1;
  } finally {
    await browser.close();
    server.kill();
  }
})();
