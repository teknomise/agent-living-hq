// Batch 2.1, from the independent review: cases the walk through the office does not meet. Fixture data.
// usage: npm run build && NODE_PATH=<with playwright-core> node edges.cjs
const h = require('./harness.cjs');
const { sleep, session, queued, tool, life, attempt, item, office } = h;
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const walking = (page) => page.$$eval('.hq-walker', (e) => e.filter((x) => x.dataset.walking).length);
const arrived = (page) => page.waitForFunction(() => [...document.querySelectorAll('.hq-walker')].every((e) => !e.dataset.walking), null, { timeout: 30000 });
const waiting = (n) => Array.from({ length: n }, (_, k) => queued(k + 1));

(async () => {
  const server = h.serve();
  const browser = await h.chrome();
  try {
    await sleep(2000);
    const ui = await office(browser);
    const { page, show } = ui;
    const list = page.locator('[aria-label="Penghuni ruangan ini"]');
    const badge = page.locator('[data-overflow="waiting"]');
    await ui.start(waiting(9));
    await sleep(1200);

    // Someone already in the room does not come in from reception.
    await badge.click();
    await sleep(200);
    check('the open list takes the keyboard', await page.evaluate(() => Boolean(document.activeElement?.closest('[aria-label="Penghuni ruangan ini"]'))));
    check('the badge says the list is open', (await badge.getAttribute('aria-expanded')) === 'true');
    await list.locator('button').last().click();
    await sleep(250);
    check('one picked from the list appears in place, without walking in', (await walking(page)) === 0, `${await walking(page)} walking`);

    // The list never outlives the overflow it belongs to.
    await badge.click();
    await sleep(200);
    show(waiting(9).map((s, k) => (k < 6 ? s : session(k + 1, { activity: tool('writing') }))));
    await sleep(600);
    check('the list closes when everyone fits again', (await list.count()) === 0, (await list.count()) ? await list.innerText() : '');

    // A hidden one that needs attention is said on the badge.
    const lost = Array.from({ length: 7 }, (_, k) => session(k + 1, { status: 'unknown', lifecycle: life('unverified'), attention: [{ id: `att_${k}`, kind: 'recovery', state: 'OPEN' }] }));
    show(lost, lost.map((s) => item(s, 'recovery')));
    await page.waitForSelector('[data-overflow="command"]');
    const words = await page.locator('[data-overflow="command"]').getAttribute('aria-label');
    check('the badge says how many of the hidden need attention', /2 perlu perhatian/.test(words), words);

    // A pinned card of one who has left blocks nobody.
    const rest = session(1, { status: 'completed', attempt: attempt('c1', 'COMPLETED'), lifecycle: life('ended') });
    const other = queued(2);
    await page.reload();
    show([rest, other]);
    await page.waitForSelector(`[data-character="${rest.id}"]`);
    await sleep(800);
    await arrived(page);
    await page.locator(`[data-character="${rest.id}"]`).click({ force: true });
    await page.locator('[data-agent-card]').waitFor({ timeout: 3000 });
    show([{ ...rest, last_activity_ms: Date.now() - 3600_000 }, other]);
    await page.waitForSelector(`[data-character="${rest.id}"]`, { state: 'detached' });
    await page.mouse.move(2, 2);
    await sleep(300);
    await page.locator(`[data-character="${other.id}"]`).hover({ force: true });
    await sleep(500);
    check('after the pinned one left, pointing at another still shows its card', (await page.locator(`[data-agent-card="${other.id}"]`).count()) === 1);

    // A short phone: the permission can still be answered.
    const small = await office(browser, { viewport: { width: 375, height: 667 }, hasTouch: true });
    const asking = session(1, { lifecycle: life('waiting_permission'), activity: tool('writing'), attention: [{ id: 'att_p', kind: 'permission', state: 'OPEN' }] });
    await small.start([asking], [item(asking)]);
    await sleep(1500);
    await small.page.locator('[data-attention]').click({ force: true });
    await sleep(1500);
    const allow = small.page.getByRole('button', { name: 'Izinkan sekali' });
    const reach = async () => allow.evaluate((b) => {
      b.scrollIntoView({ block: 'nearest' });
      const r = b.getBoundingClientRect();
      return { bottom: Math.round(r.bottom), on: b === document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) || b.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)) };
    }).catch((e) => ({ on: false, why: String(e).slice(0, 80) }));
    const at = await reach();
    check('on a 375x667 phone the permission button can be reached', at.on, JSON.stringify(at));
    await small.context.close();
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
  } catch (e) {
    check('script', false, String(e).slice(0, 700));
  } finally {
    await browser.close();
    server.kill();
  }
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
