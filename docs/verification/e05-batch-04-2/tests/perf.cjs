// Batch 4.2: what the Multi view costs, with 250 sessions available and four panels open. Fixtures, no
// runtime. The same script runs against the built UI of batch 4.1 and of 4.2 (PORT).
const h = require('../../e05-batch-02-1/tests/harness.cjs');
const { comms, fixtures, make, say } = require('../../e05-batch-03-1/tests/comms-harness.cjs');
const { sleep, life } = h;

const median = (a) => [...a].sort((x, y) => x - y)[Math.floor(a.length / 2)];

process.on('unhandledRejection', (e) => { console.log('Error ' + String(e).slice(0, 500)); process.exit(1); });
(async () => {
  const state = fixtures();
  for (let i = 9; i <= 250; i++) state.all[`more${i}`] = make(i, { events: [say(`x${i}`, `Pekerjaan ${i} selesai.`)] });
  const id = Object.fromEntries(Object.entries(state.all).map(([k, v]) => [k, v.summary.id]));
  const browser = await h.chrome();
  const ui = await comms(browser, { scale: 1, state });
  const { page } = ui;
  const cdp = await ui.context.newCDPSession(page);
  await cdp.send('Performance.enable');
  const metric = async (name) => (await cdp.send('Performance.getMetrics')).metrics.find((m) => m.name === name).value;
  const heap = async () => { await cdp.send('HeapProfiler.collectGarbage'); await sleep(300); return (await metric('JSHeapUsedSize')) / 1048576; };
  let requests = 0;
  page.on('request', (r) => { if (r.url().includes('/api/')) requests++; });
  await page.addInitScript(() => {
    window.__all = [];
    const Real = window.WebSocket;
    window.WebSocket = class extends Real { constructor(u, p) { super(u, p); window.__all.push(this); } };
  });
  await ui.start();
  await page.evaluate((v) => localStorage.setItem('ahq.multi.v1.owner', v), JSON.stringify({ mode: 'grid', slots: [id.running, id.asking, id.longTalk, id.finished], active: 0, ratio: 0.5 }));
  await page.reload();
  await page.waitForSelector('[data-multi]').catch(async () => { await page.getByRole('tab', { name: /Multi/ }).first().click(); });
  await page.waitForSelector('[data-panel-session]');
  await sleep(4000);
  const out = {};
  console.log('PERF-STEP ' + JSON.stringify(out));
  out.sockets = await page.evaluate(() => window.__all.filter((s) => s.readyState === 1 || s.readyState === 0).length);

  // Idle for a minute: requests and main-thread time.
  requests = 0;
  const busy0 = await metric('TaskDuration');
  await sleep(60_000);
  out.requestsPerMinute = requests;
  console.log('PERF-STEP ' + JSON.stringify(out));
  out.cpuIdlePercent = +(((await metric('TaskDuration')) - busy0) / 60 * 100).toFixed(2);

  // Ten seconds of a running agent talking, five events a second.
  const busy1 = await metric('TaskDuration');
  for (let i = 0; i < 50; i++) { ui.stream(ui.state.all.running, say('perf', ` kata${i}`)); await sleep(200); }
  out.cpuStreamingPercent = +(((await metric('TaskDuration')) - busy1) / 10 * 100).toFixed(2);
  out.heapMB = +(await heap()).toFixed(1);
  console.log('PERF-STEP ' + JSON.stringify(out));

  // From the server saying it to the screen showing it.
  const appears = (sid, text) => page.waitForFunction(
    ([sid, text]) => document.querySelector(`[data-panel-session="${sid}"]`)?.textContent.includes(text), [sid, text], { polling: 'raf', timeout: 15000 },
  );
  const times = [];
  const f = ui.state.all.finished;
  for (let i = 0; i < 7; i++) {
    const word = i % 2 ? 'completed' : 'cancelled';
    const label = i % 2 ? 'SELESAI' : 'DIBATALKAN';
    const seen = appears(id.finished, label);
    await sleep(50);
    const at = Date.now();
    f.summary.status = f.detail.status = word;
    ui.publish();
    await seen;
    times.push(Date.now() - at);
    await sleep(300);
  }
  out.statusUpdateMs = median(times);
  console.log('PERF-STEP ' + JSON.stringify(out));
  const asks = [];
  // The running session: only an instruction that runs can ask.
  const t = ui.state.all.running;
  for (let i = 0; i < 5; i++) {
    const item = { id: `att_perf_${i}`, session_id: id.running, kind: 'permission', state: 'OPEN', reason: 'x', created_ms: Date.now(), native_request_id: `per_perf${i}`, attempt_id: t.summary.attempt.attempt_id, actions: ['open'], detail: {} };
    t.summary.status = t.detail.status = 'running';
    t.summary.lifecycle = t.detail.lifecycle = life('waiting_permission');
    t.summary.attention = t.detail.attention = [{ id: item.id, kind: 'permission', state: 'OPEN' }];
    t.detail.pending_permissions = [{ id: `per_perf${i}`, action: 'shell', resources: [`echo izin-${i}`] }];
    ui.state.items.push(item);
    const seen = appears(id.running, `echo izin-${i}`);
    await sleep(50);
    const at = Date.now();
    ui.publish();
    await seen;
    asks.push(Date.now() - at);
    ui.state.items = ui.state.items.filter((x) => x.id !== item.id);
    t.summary.attention = t.detail.attention = [];
    t.detail.pending_permissions = [];
    ui.publish();
    await sleep(500);
  }
  out.permissionShownMs = median(asks);
  console.log('PERF-STEP ' + JSON.stringify(out));

  const switches = [];
  for (let i = 0; i < 6; i++) {
    for (const label of ['Focus', 'Split', 'Grid']) {
      switches.push(await page.evaluate((label) => new Promise((done) => {
        const b = [...document.querySelectorAll('[data-multi] button')].find((x) => x.textContent.trim() === label);
        const t0 = performance.now();
        b.click();
        requestAnimationFrame(() => requestAnimationFrame(() => done(performance.now() - t0)));
      }), label));
      await sleep(150);
    }
  }
  out.layoutSwitchMs = +median(switches).toFixed(1);
  console.log('PERF-STEP ' + JSON.stringify(out));

  // Panels emptied and filled again, forty times.
  const before = await heap();
  const cycle = async () => {
    await page.locator('[data-panel="3"]').getByRole('button', { name: 'Keluarkan dari panel' }).click();
    await page.locator('[data-panel="3"]').getByRole('button', { name: /Pilih sesi/ }).click();
    await page.locator(`[data-pick="${id.finished}"]`).click();
  };
  for (let i = 0; i < 20; i++) await cycle();
  const middle = await heap();
  for (let i = 0; i < 20; i++) await cycle();
  const after = await heap();
  out.heapGrowth20MB = +(middle - before).toFixed(2);
  out.heapGrowth40MB = +(after - before).toFixed(2);
  out.socketsAfter = await page.evaluate(() => window.__all.filter((s) => s.readyState === 1 || s.readyState === 0).length);
  out.errors = ui.errors.length;
  console.log('PERF ' + JSON.stringify(out));
  await browser.close();
})();
