// E05 Batch 5.1: what one signed-in page costs while a session runs, to compare with the build of
// batch 4.3 (same script, other binaries and UI). 60 s in Multi-Agent with one running session:
// requests of the page, sockets opened, frames, and CPU time of the Control Plane and the database.
// usage: SP=<scratch> [DIST=<built UI>] ../../e05-batch-03-3/tests/run.sh fake ../../e05-batch-05-1/tests/load.cjs
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const C = process.env.AHQ_C, URL = 'http://127.0.0.1:3919/';
const sh = (cmd) => execFileSync('docker', ['exec', C, 'sh', '-c', cmd], { encoding: 'utf8' }).trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// utime + stime of one process, in clock ticks of 10 ms.
const ticks = (name) => Number(sh(`p=$(pgrep -f "^/bin2/${name}" | head -1); awk '{print $14 + $15}' /proc/$p/stat`));

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const page = await (await browser.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
  const requests = {};
  let sockets = 0, frames = 0, counting = false;
  page.on('request', (r) => {
    const path = new global.URL(r.url()).pathname;
    if (counting && path.startsWith('/api/')) {
      const key = path.replace(/ses-[0-9a-f]+/, ':id');
      requests[key] = (requests[key] ?? 0) + 1;
    }
  });
  page.on('websocket', (ws) => {
    sockets += 1;
    ws.on('framereceived', () => { if (counting) frames += 1; });
  });
  try {
    await page.goto(URL);
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
    const id = await page.evaluate(async () => {
      const post = (p, b, m = 'POST') => fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: JSON.stringify(b) }).then((r) => r.json());
      const w = (await post('/workspaces', { name: 'e07-ws' })).id;
      await post('/me/workspace', { workspace_id: w }, 'PUT');
      return (await post('/sessions', { workspace_id: w, prompt: 'HOLD load', client_request_id: 'e0551-load-0001' })).id;
    });
    await page.evaluate((v) => localStorage.setItem('ahq.multi.v1.owner', v), JSON.stringify({ mode: 'split', slots: [id, null, null, null], active: 0, ratio: 0.5 }));
    await page.reload();
    await page.waitForSelector('select[aria-label=Workspace]');
    await page.getByRole('tab', { name: /Multi/ }).first().click();
    await sleep(8000);
    const opened = sockets;
    const before = [ticks('agent-hq-server'), ticks('surreal')];
    counting = true;
    await sleep(60000);
    counting = false;
    const after = [ticks('agent-hq-server'), ticks('surreal')];
    console.log(JSON.stringify({
      seconds: 60,
      requests,
      total_requests: Object.values(requests).reduce((a, b) => a + b, 0),
      sockets_opened_to_here: opened,
      sockets_opened_during: sockets - opened,
      frames,
      cpu_ms: { control_plane: (after[0] - before[0]) * 10, database: (after[1] - before[1]) * 10 },
    }));
  } finally {
    await browser.close();
  }
})();
