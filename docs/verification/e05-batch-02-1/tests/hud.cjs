// E05 batch 2 (from batch 1): the HUD stays one row with nothing cut off, at its fullest (large numbers, every chip),
// while live, while the data is old, and while the backend is in trouble. The server is answered by the test itself; only the built UI runs.
// usage: npm run build && NODE_PATH=<with playwright-core> node hud.cjs   (serves ../../../../dist itself)
const { chromium } = require('playwright-core');
const { spawn } = require('child_process');
const path = require('path');
const R = path.resolve(__dirname, '../../../..');
const PORT = 3921;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const counts = { total: 288, working: 12, queued: 240, disturbed: 3, needs_you: 15, needs_you_sessions: 14 };

(async () => {
  const server = spawn('node', [`${R}/node_modules/vite/bin/vite.js`, 'preview', '--host', '127.0.0.1', '--port', String(PORT), '--strictPort'], { cwd: R, stdio: 'ignore' });
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  let bad = 0;
  try {
    await sleep(2000);
    for (const [link, width] of ['live', 'connecting', 'stale', 'degraded', 'down'].flatMap((l) => [390, 768, 1024, 1280, 1366, 1440, 1600, 1920].map((w) => [l, w]))) {
      const page = await browser.newPage({ viewport: { width, height: 800 } });
      await page.route('**/api/**', (route) => {
        const p = new URL(route.request().url()).pathname.replace('/api', '');
        const body = {
          '/me': { principal: 'owner', workspace_id: 'w1' },
          '/workspaces': { workspaces: [{ id: 'w1', name: 'e07-ws', canonical_path: '/w' }] },
          '/healthz': { status: 'ok', database: 'ok' },
          '/sessions': { sessions: [], next: null, counts },
          '/attention': { items: [] },
        }[p] ?? {};
        if (p === '/healthz' && link === 'down') return route.fulfill({ status: 502, body: 'bad gateway' });
        if (p === '/healthz' && link === 'degraded') return route.fulfill({ json: { status: 'ok', database: 'unavailable' } });
        return route.fulfill({ json: body });
      });
      await page.routeWebSocket('**/api/ws/workspace*', (ws) => {
        if (link === 'connecting') return;
        ws.send(JSON.stringify({ kind: 'snapshot', seq: 1, sessions: [], next: null, counts, attention: [], executor: 'connected' }));
        if (link === 'stale' || link === 'down') setTimeout(() => ws.close(), 300);
      });
      await page.goto(`http://127.0.0.1:${PORT}/`);
      await page.waitForSelector('header [role=status], header button', { timeout: 15000 });
      await sleep(1200);
      const found = await page.evaluate(() => {
        const header = document.querySelector('header');
        const cut = [...header.querySelectorAll('button, [role=status]')]
          .filter((e) => e.offsetParent && e.getBoundingClientRect().right > window.innerWidth + 0.5 && !e.closest('.hq-popover-enter'))
          .map((e) => (e.getAttribute('aria-label') || e.textContent).trim().slice(0, 24));
        const status = [...header.querySelectorAll('[role=status]')].filter((e) => e.offsetParent).map((e) => e.getAttribute('aria-label'));
        // Basic accessibility: every visible control has a name a screen reader can say.
        const unnamed = [...document.querySelectorAll('button, [role=tab], select, input, textarea')]
          .filter((e) => e.offsetParent && !(e.getAttribute('aria-label') || e.getAttribute('title') || e.getAttribute('placeholder') || e.textContent.trim() || e.closest('label'))).length;
        return { cut, unnamed, height: header.getBoundingClientRect().height, counts: status.some((s) => s && s.includes('gangguan')) };
      });
      // The counts themselves are required on the desktop widths.
      const ok = found.cut.length === 0 && found.unnamed === 0 && found.height <= 57 && (width < 1280 || link === 'connecting' || found.counts);
      if (!ok) bad++;
      console.log(`${ok ? 'PASS' : 'NOT-OK'}  HUD ${link} ${width} - ${JSON.stringify(found)}`);
      await page.close();
    }
  } finally {
    await browser.close();
    server.kill();
  }
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
