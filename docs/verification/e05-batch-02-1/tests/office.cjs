// E05.03 + Batch 2.1: the office in a real Chrome with the built UI. The server is answered by the test
// itself, so every number here is a fixture: it is no evidence of parallel native execution.
// usage: npm run build && NODE_PATH=<with playwright-core and axe-core> SHOTS=<dir> node office.cjs
const h = require('./harness.cjs');
const fs = require('fs');
const path = require('path');
const { OUT, sleep, attempt, life, session, queued, tool, crowd, item, office, seen, fps } = h;
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const CAPACITY = { command: 5, research: 4, development: 5, pantry: 4, operations: 4, waiting: 6 };
const still = (page) => page.waitForFunction(() => [...document.querySelectorAll('.hq-walker')].every((e) => !e.dataset.walking), null, { timeout: 30000 });
const who = (page) => page.$$eval('[data-character]', (all) => all.map((e) => `${e.dataset.character} ${e.dataset.variant} ${e.getAttribute('aria-label').split(',')[0]}`).sort());
const axe = async (page, what) => {
  await page.addScriptTag({ path: require.resolve('axe-core/axe.min.js') });
  const found = await page.evaluate(async () => (await window.axe.run(document, { resultTypes: ['violations'] })).violations
    .filter((v) => v.impact === 'serious' || v.impact === 'critical')
    .map((v) => ({ rule: v.id, impact: v.impact, nodes: v.nodes.map((n) => n.target.join(' ')) })));
  console.log(`AXE ${what} ${JSON.stringify(found.map((v) => [v.rule, v.impact, v.nodes.length, v.nodes.slice(0, 3)]))}`);
  // What the office itself draws must be clean.
  const ours = found.flatMap((v) => v.nodes).filter((n) => /data-character|data-attention|data-overflow|data-agent-card|hq-walker|hq-character|Penghuni|Info agen/.test(n));
  check(`accessibility: nothing serious in ${what} comes from the characters, card or list`, ours.length === 0, ours.join(' ; '));
  return found;
};

const shot = async (page, name) => {
  for (const [w, h] of [[1440, 900], [1280, 800]]) {
    await page.setViewportSize({ width: w, height: h });
    await sleep(500);
    await page.screenshot({ path: `${OUT}/${name}-${w}x${h}.png` });
  }
  await page.setViewportSize({ width: 1440, height: 900 });
  await sleep(300);
};

(async () => {
  const server = h.serve();
  const browser = await h.chrome();
  const perf = { device: `headless Chrome ${browser.version()}, 1440x900, software rendering, ${require('os').cpus().length} CPU, load ${require('os').loadavg()[0].toFixed(1)}` };
  try {
    await sleep(2000);
    const ui = await office(browser);
    const { page, show } = ui;
    await ui.start();

    for (const n of [0, 1, 3, 10, 25, 50]) {
      const all = crowd(n);
      show(all);
      await sleep(600);
      await still(page);
      const s = await seen(page);
      const spots = new Set(s.characters.map((c) => c.at));
      check(`T22 T17 ${n} characters: none missing, none on the same spot`, s.characters.length + s.hidden === n && spots.size === s.characters.length, `${s.characters.length} drawn + ${s.hidden} counted`);
      const drawn = await page.$$eval('[data-character]', (e) => e.map((x) => { const r = x.getBoundingClientRect(); return [x.dataset.room, Math.round(r.width), Math.round(r.height), x.dataset.variant]; }));
      const per = drawn.reduce((m, [room]) => ({ ...m, [room]: (m[room] ?? 0) + 1 }), {});
      check(`capacity at ${n}: no room draws more than it has places`, Object.entries(per).every(([room, k]) => k <= CAPACITY[room]), JSON.stringify(per));
      check(`at ${n} every character is its own size`, drawn.every(([, w, hh]) => w < 120 && hh < 160), JSON.stringify(drawn.slice(0, 3)));
      if (n === 50) check('at least 6 variants are on screen', new Set(drawn.map((d) => d[3])).size >= 6, `${new Set(drawn.map((d) => d[3])).size}`);
      if (n === 10) await shot(page, '11-office-ten-agents-fixture');
      if (n === 50) await shot(page, '12-office-fifty-agents-fixture');
    }
    {
      const all = Array.from({ length: 50 }, (_, k) => queued(k + 1));
      show(all);
      await sleep(600);
      await still(page);
      await page.locator('[data-overflow]').first().click();
      const list = page.locator('[aria-label="Penghuni ruangan ini"]');
      const listed = await list.locator('button').count();
      check('T22 the list holds every occupant of the room', listed === 50 && /50 agen/i.test(await list.innerText()), `${listed}`);
      await axe(page, 'occupant list');
      const name = await list.locator('button').last().locator('span').first().innerText();
      await list.locator('button').last().click();
      await sleep(800);
      await still(page);
      const picked = await page.$$eval('[data-character][aria-pressed=true]', (e) => e.map((x) => x.getAttribute('aria-label')));
      check('one chosen from the list is drawn and marked', picked.length === 1 && picked[0].startsWith(name), `${name} / ${picked}`);
      await page.keyboard.press('Escape');
      // A real server keeps its sessions; this one swaps them, so what the page had read of the old ones goes.
      show([]);
      await page.reload();
      await page.waitForSelector('image[href="/assets/office-floorplan-standby.png"]');
    }
    const text = await page.evaluate(() => document.body.innerText);
    check('T20 no example data in the office', !/agent-hq #9ab1|Claude · agent-hq|EIFS|DEMO/.test(text));
    check('T15 history long ended is not drawn', await (async () => {
      show([session(1, { status: 'completed', last_activity_ms: Date.now() - 3600_000, attempt: attempt('old', 'COMPLETED'), lifecycle: life('ended') })]);
      await sleep(600);
      return (await seen(page)).characters.length === 0;
    })());

    // Identity and room.
    const a = session(1, { activity: tool('writing') });
    const b = queued(2);
    show([a, b]);
    await sleep(4000);
    let s = await seen(page);
    const of = (id) => s.characters.find((c) => c.id === id);
    check('T01 T02 T03 two sessions of one workspace are two characters', s.characters.length === 2);
    check('T08 the queued one waits in the waiting area', of(b.id)?.room === 'waiting' && of(a.id)?.room === 'development', `${of(a.id)?.room} ${of(b.id)?.room}`);
    const looks = await who(page);
    await page.reload();
    await page.waitForSelector('[data-character]');
    await sleep(800);
    check('name and look survive a reload', JSON.stringify(await who(page)) === JSON.stringify(looks), looks.join(' | '));
    const again = await seen(page);
    check('T04 a reload keeps the identity', JSON.stringify(again.characters.map((c) => c.label).sort()) === JSON.stringify(s.characters.map((c) => c.label).sort()));
    const before = ui.connections();
    ui.drop();
    await sleep(2500);
    s = await seen(page);
    check('T05 a reconnect makes no double', ui.connections() > before && s.characters.length === 2, `connections ${ui.connections()}`);
    check('name and look survive a reconnect', JSON.stringify(await who(page)) === JSON.stringify(looks));

    // Status and tool follow the server.
    for (const [kind, room] of [['reading', 'research'], ['test', 'operations'], ['writing', 'development']]) {
      const t0 = Date.now();
      show([{ ...a, activity: tool(kind) }, b]);
      await page.waitForSelector(`[data-character="${a.id}"][data-activity="${kind}"]`);
      perf[`update_${kind}_ms`] = Date.now() - t0;
      // A change of room for other work waits until the work has lasted.
      await page.waitForSelector(`[data-character="${a.id}"][data-room="${room}"]`, { timeout: 9000 }).catch(() => {});
      await still(page);
      s = await seen(page);
      check(`T06 T07 ${kind} is shown in ${room} when the server says it`, of(a.id).room === room, of(a.id).room);
    }
    show([a, b]);
    s = await seen(page);
    await sleep(4000);
    const stillness = (x) => JSON.stringify(x.characters.map((c) => [c.id, c.activity, c.room]));
    const first = stillness(await seen(page));
    await sleep(4000);
    check('T18 animation changes nothing by itself', stillness(await seen(page)) === first);

    // Disconnected and unknown.
    const lost = session(3, { status: 'unknown', lifecycle: life('unverified') });
    const cut = session(4, { lifecycle: life('running', 'disconnected') });
    show([a, b, lost, cut]);
    await sleep(5000);
    s = await seen(page);
    check('T09 unknown and disconnected stand apart from the queue and do not move', [lost.id, cut.id].every((id) => of(id).room === 'command' && of(id).motion === 'none'), JSON.stringify([of(lost.id).activity, of(cut.id).activity]));

    // Attention.
    const asking = { ...a, lifecycle: life('waiting_permission'), attention: [{ id: `att_${a.id}_1`, kind: 'permission', state: 'OPEN' }] };
    let t0 = Date.now();
    show([asking, b], [item(a)]);
    await page.waitForSelector(`[data-attention="att_${a.id}_1"]`);
    perf.attention_shown_ms = Date.now() - t0;
    s = await seen(page);
    check('T10 the mark is on the one who asks and on no queued one', s.attention.length === 1 && s.characters.find((c) => c.id === a.id).label.includes('Permintaan izin'));
    await axe(page, 'office with a permission asked');
    await page.locator('[data-attention]').click({ force: true });
    await sleep(1200);
    check('the mark leads to a permission card one can answer', (await page.getByRole('button', { name: 'Izinkan sekali' }).count()) === 1);
    const chosen = () => page.evaluate(() => JSON.parse(sessionStorage.getItem('ahq.ui.v1') || '{}').sessionId);
    check('the mark opens the request of that session', (await chosen()) === a.id);
    t0 = Date.now();
    show([a, b], []);
    await page.waitForSelector('[data-attention]', { state: 'detached' });
    perf.attention_cleared_ms = Date.now() - t0;
    check('T11 the mark leaves when the server says it is decided', (await seen(page)).attention.length === 0);

    // Card and selection.
    await page.getByRole('button', { name: /close|tutup/i }).first().click({ timeout: 1000 }).catch(() => {});
    await page.mouse.move(2, 2);
    await page.locator(`[data-character="${b.id}"]`).hover({ force: true });
    const card = page.locator('[data-agent-card]');
    await card.waitFor({ timeout: 3000 });
    const overlap = async (id) => page.evaluate((id) => {
      const c = document.querySelector(`[data-character="${id}"]`).getBoundingClientRect();
      const d = document.querySelector('[data-agent-card]').getBoundingClientRect();
      return {
        covers: c.left < d.right && d.left < c.right && c.top < d.bottom && d.top < c.bottom,
        inside: d.left >= 0 && d.top >= 0 && d.right <= innerWidth && d.bottom <= innerHeight,
      };
    }, id);
    const o = await overlap(b.id);
    const words = await card.innerText();
    check('T12 the card is of the one pointed at', words.includes('OpenCode 02') && words.includes('Mengantre') && words.includes(b.objective), words.replace(/\n/g, ' | '));
    const order = ['OpenCode 02', 'Menunggu slot eksekusi', 'Pekerjaan', 'Aktivitas', 'Terakhir', 'Workspace', 'Runtime', 'Buka percakapan'].map((w) => words.indexOf(w));
    check('the card reads name, status, work, last, workspace, runtime, actions', order.every((x, i) => x >= 0 && (i === 0 || x > order[i - 1])), order.join(','));
    check('the card does not cover its character and stays in view', !o.covers && o.inside, JSON.stringify(o));
    await shot(page, '04-fixture-hover-card');
    await page.mouse.move(2, 2);
    await card.waitFor({ state: 'detached', timeout: 3000 });
    await page.locator(`[data-character="${b.id}"]`).click({ force: true });
    await sleep(800);
    check('T13 a click selects that session and opens its panel', (await chosen()) === b.id && (await page.locator(`[data-character="${b.id}"][aria-pressed=true]`).count()) === 1 && (await page.locator('aside').count()) > 0);
    await card.getByText('Detail teknis').click();
    check('the full session ID is in the technical details', (await card.innerText()).includes(b.id));
    await axe(page, 'card');
    check('selecting starts nothing', ui.posts.filter((p) => /\/sessions/.test(p)).length === 0, ui.posts.join(','));
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    await sleep(600);
    let t = Date.now();
    await page.getByRole('tab', { name: /Office/ }).first().click();
    await page.waitForSelector(`[data-character="${b.id}"]`);
    perf.mode_switch_ms = Date.now() - t;
    check('T14 the selection stays over a change of mode', (await chosen()) === b.id && (await page.locator(`[data-character="${b.id}"][aria-pressed=true]`).count()) === 1);
    await page.locator(`[data-character="${a.id}"]`).focus();
    await card.waitFor({ timeout: 3000 });
    await page.keyboard.press('Enter');
    await sleep(500);
    check('keyboard: focus shows the card and Enter selects', (await chosen()) === a.id);
    await card.getByRole('button', { name: 'Buka percakapan' }).click();
    await sleep(500);
    check('the card leads to Communication of that session', (await page.locator('[data-character]').count()) === 0 && (await chosen()) === a.id);
    await page.getByRole('tab', { name: /Office/ }).first().click();

    // Old data is not live.
    show([a, b]);
    await sleep(600);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await page.route('**/api/**', (route) => route.fulfill({ status: 502, body: '' }));
    await page.routeWebSocket('**/api/ws/workspace*', (ws) => ws.close());
    ui.drop();
    await page.getByText('DATA LAMA').first().waitFor({ timeout: 20000 });
    await sleep(800);
    s = await seen(page);
    const badges = await page.$$eval('[data-session-badge]', (e) => e.map((x) => x.textContent));
    check('T16 old data: nothing moves and nothing says LIVE', s.characters.every((c) => c.motion === 'none' && c.label.includes('Data lama')) && !badges.includes('LIVE') && (await page.getByText('LIVE', { exact: true }).count()) === 0, JSON.stringify(badges));
    await shot(page, '10-fixture-data-stale');
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
    await ui.context.close();

    // Reduced motion and touch.
    const calm = await office(browser, { reducedMotion: 'reduce', hasTouch: true });
    await calm.start([session(1, { activity: tool('writing') })]);
    calm.show([session(1, { activity: tool('reading') }), queued(2)]);
    await sleep(2500);
    const moving = await calm.page.evaluate(() => ({
      animations: document.getAnimations().filter((x) => x.playState === 'running' && /hq-(char|attention)/.test(x.animationName || '')).length,
      walking: [...document.querySelectorAll('.hq-walker')].filter((e) => e.dataset.walking).length,
    }));
    check('T19 reduced motion: nothing bobs or walks', moving.animations === 0 && moving.walking === 0, JSON.stringify(moving));
    await calm.page.locator('[data-character]').first().tap({ force: true });
    check('touch: a tap opens the card', (await calm.page.locator('[data-agent-card]').count()) === 1);
    await calm.context.close();

    // Each volume the PM names, standing still.
    perf.volumes = {};
    for (const n of [1, 3, 10, 25, 50]) {
      const v = await office(browser);
      await v.start(crowd(n));
      await sleep(3000);
      await still(v.page);
      const cdp = await v.context.newCDPSession(v.page);
      await cdp.send('Performance.enable');
      const read = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
      await cdp.send('HeapProfiler.collectGarbage');
      const m0 = await read();
      const frames = await fps(v.page);
      const m1 = await read();
      perf.volumes[n] = {
        fps: frames,
        cpu_share: Number(((m1.TaskDuration - m0.TaskDuration) / (m1.Timestamp - m0.Timestamp)).toFixed(2)),
        heap_mb: Number((m0.JSHeapUsedSize / 1048576).toFixed(1)),
        dom_nodes: m0.Nodes,
      };
      await v.context.close();
    }
    // Performance with a full office.
    const big = await office(browser);
    await big.start(crowd(50));
    await sleep(3000);
    const cdp = await big.context.newCDPSession(big.page);
    await cdp.send('Performance.enable');
    const metrics = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
    const collect = async () => { await cdp.send('HeapProfiler.collectGarbage'); return metrics(); };
    const m0 = await collect();
    perf.fps_50_standing = await fps(big.page);
    const m1 = await metrics();
    perf.cpu_share_50_standing = Number((((m1.TaskDuration - m0.TaskDuration) / (m1.Timestamp - m0.Timestamp))).toFixed(2));
    const moved = crowd(50).map((x, k) => (x.status === 'queued' && k % 2 ? session(k + 1, { activity: tool('reading') }) : x));
    big.show(moved);
    perf.fps_50_walking = await fps(big.page);
    for (let i = 0; i < 60; i++) {
      big.show(i % 2 ? moved : crowd(50));
      await sleep(100);
    }
    await sleep(3000);
    const m2 = await collect();
    for (let i = 0; i < 60; i++) {
      big.show(i % 2 ? moved : crowd(50));
      await sleep(100);
    }
    await sleep(3000);
    const m3 = await collect();
    perf.heap_mb = [m0, m2, m3].map((m) => Number((m.JSHeapUsedSize / 1048576).toFixed(1)));
    perf.dom_nodes = [m0.Nodes, m2.Nodes, m3.Nodes];
    const idle = await office(browser);
    await idle.start();
    perf.fps_empty = await fps(idle.page);
    await big.context.close();
    await idle.context.close();
    const small = await office(browser);
    await small.start([session(1, { activity: tool('writing') }), queued(2), queued(3)]);
    await sleep(1500);
    perf.fps_3 = await fps(small.page);
    await small.context.close();
    console.log('PERF ' + JSON.stringify(perf));
    check('every volume holds at least 30 FPS', Object.values(perf.volumes).every((v) => v.fps >= 30), Object.values(perf.volumes).map((v) => v.fps).join('/'));
    check('T24 attention shown within 300 ms of the frame', perf.attention_shown_ms <= 300, `${perf.attention_shown_ms} ms`);
    check('at least 30 FPS with 50 characters on this machine', perf.fps_50_standing >= 30 && perf.fps_50_walking >= 30, `${perf.fps_50_standing}/${perf.fps_50_walking}`);
  } catch (e) {
    check('script', false, String(e).slice(0, 900));
    for (const c of browser.contexts()) await c.pages()[0]?.screenshot({ path: `${OUT}/99-trouble.png` }).catch(() => {});
  } finally {
    await browser.close();
    server.kill();
  }
  fs.writeFileSync(path.join(OUT, 'perf-office.json'), JSON.stringify(perf, null, 2));
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
