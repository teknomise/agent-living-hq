// E05 batch 5.3: what Office, Comms and Multi load and cost, for one build of the UI
// (DIST=<folder> run.sh fake load.cjs). Run once with the build before this batch and once after.
const { chromium } = require('playwright-core');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const BASE = 'http://127.0.0.1:3919';
(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const rounds = [];
  let made = false;
  for (let round = 0; round < 7; round++) {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    const files = [];
    page.on('response', (r) => { if (/\/assets\/.*\.(js|css)$/.test(r.url())) files.push(r.url().split('/').pop()); });
    const cdp = await context.newCDPSession(page);
    await cdp.send('Performance.enable');
    const metrics = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
    await page.goto(BASE + '/');
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
    if (!made) {
      made = true;
      await page.evaluate(async () => {
        const call = async (p, body) => (await fetch('/api' + p, { method: 'POST', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: JSON.stringify(body) })).json();
        const w = (await call('/workspaces', { name: 'e07-ws' })).id;
        for (let i = 0; i < 4; i++) await call('/sessions', { workspace_id: w, prompt: 'SH:fast', client_request_id: `e053-load-000${i}` });
      });
      await sleep(6000);
    }
    for (const name of ['Office', 'Comms', 'Multi']) { await page.getByRole('tab', { name: new RegExp(name) }).first().click(); await sleep(1500); }
    await cdp.send('HeapProfiler.collectGarbage');
    const m = await metrics();
    rounds.push({ script: m.ScriptDuration * 1000, task: m.TaskDuration * 1000, heap: m.JSHeapUsedSize / 1e6 });
    if (round === 0) console.log('FILES', JSON.stringify([...new Set(files)]));
    await context.close();
  }
  const median = (k) => [...rounds.map((r) => r[k])].sort((a, b) => a - b)[3];
  console.log('MEASURE load', JSON.stringify({ script_ms: Math.round(median('script')), task_ms: Math.round(median('task')), heap_mb: Number(median('heap').toFixed(2)) }));
  await browser.close();
})();
