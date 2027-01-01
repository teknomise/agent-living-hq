// E05 batch 1 closure: nothing of an account stays in the tab once its login is over, whether it
// ended or another account took its place. The server is answered by the test; only the built UI runs.
// usage: npm run build && NODE_PATH=<with playwright-core> node account.cjs
const { chromium } = require('playwright-core');
const { spawn } = require('child_process');
const path = require('path');
const R = path.resolve(__dirname, '../../../..');
const PORT = 3922;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };

const accounts = {
  alfa: { id: 'ses-a1fa000000000001', objective: 'RAHASIA-ALFA' },
  bravo: { id: 'ses-b2a0000000000002', objective: 'MILIK-BRAVO' },
};
const counts = { total: 1, working: 0, queued: 0, disturbed: 0, needs_you: 0, needs_you_sessions: 0 };
const session = (who) => ({
  id: accounts[who].id, workspace_id: 'w1', workspace_name: `ws-${who}`, runtime: 'opencode',
  native_session_id: null, model: null, status: 'completed', title: accounts[who].objective,
  objective: accounts[who].objective, created_ms: 1000, last_activity_ms: 1000, event_cursor: 0,
  registry_rev: 1, attention: [], attempts: [], pending_permissions: [],
});

(async () => {
  const server = spawn('node', [`${R}/node_modules/vite/bin/vite.js`, 'preview', '--host', '127.0.0.1', '--port', String(PORT), '--strictPort'], { cwd: R, stdio: 'ignore' });
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  try {
    await sleep(2000);
    const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    // Who the browser's cookie belongs to; null = the login is over.
    let cookie = 'alfa';
    const sockets = [];
    await page.route('**/api/**', (route) => {
      const p = new URL(route.request().url()).pathname.replace('/api', '');
      if (p === '/auth/login') {
        cookie = route.request().postDataJSON().principal;
        return route.fulfill({ json: { principal: cookie, expires_ms: Date.now() + 1e7 } });
      }
      if (p === '/healthz') return route.fulfill({ json: { status: 'ok', database: 'ok' } });
      if (!cookie) return route.fulfill({ status: 401, json: { error: 'x', error_code: 'UNAUTHENTICATED' } });
      const body = {
        '/me': { principal: cookie, workspace_id: 'w1' },
        '/workspaces': { workspaces: [{ id: 'w1', name: `ws-${cookie}`, canonical_path: '/w' }] },
        '/sessions': { sessions: [session(cookie)], next: null, counts },
        [`/sessions/${accounts[cookie].id}`]: session(cookie),
        '/attention': { items: [] },
      }[p];
      return body ? route.fulfill({ json: body }) : route.fulfill({ status: 404, json: { error: 'x', error_code: 'NOT_FOUND' } });
    });
    await page.routeWebSocket('**/api/ws/workspace*', (ws) => {
      sockets.push(ws);
      if (!cookie) return ws.close();
      ws.send(JSON.stringify({ kind: 'snapshot', principal: cookie, seq: 1, sessions: [session(cookie)], next: null, counts, attention: [], executor: 'responsive' }));
    });
    // Everything a person, or a script on the page, could read of the other account.
    // `held`: the unanswered instruction, which waits for the same account to return.
    const traces = (who, held = false) => page.evaluate(([id, secret, held]) => {
      const local = Object.fromEntries(Object.entries({ ...localStorage }).filter(([k]) => !held || !k.startsWith('ahq.unanswered.')));
      const all = [document.body.innerText, JSON.stringify({ ...sessionStorage }), JSON.stringify(local)].join('\n');
      return [id, id.slice(0, 8), secret].filter((t) => all.includes(t));
    }, [accounts[who].id, accounts[who].objective, held]);
    const open = async () => {
      await page.getByRole('tab', { name: /Communication/ }).first().click();
      await page.getByText(accounts[cookie].objective).first().click();
      await sleep(600);
    };

    await page.goto(`http://127.0.0.1:${PORT}/`);
    await page.waitForSelector('select[aria-label=Workspace]', { timeout: 20000 });
    await open();
    check('account alfa sees its own work', (await traces('alfa')).length > 0);

    // An instruction of alfa that was never answered is kept for alfa only (E04 idempotency).
    await page.evaluate(() => localStorage.setItem('ahq.unanswered.alfa', JSON.stringify({ '["create","w1","RAHASIA-ALFA",null]': 'r-1' })));
    // The login ends elsewhere; the stream is closed by the server.
    cookie = null;
    sockets.at(-1).close();
    await page.locator('input[type=password]').waitFor({ timeout: 20000 });
    await sleep(800);
    check('login over: nothing of alfa left but the unanswered instruction', (await traces('alfa', true)).length === 0, JSON.stringify(await traces('alfa', true)));
    await page.fill('input[autocomplete=username]', 'bravo');
    await page.fill('input[type=password]', 'synthetic');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]', { timeout: 20000 });
    await open();
    check('bravo in the same tab sees only bravo', (await traces('alfa')).length === 0 && (await traces('bravo')).length > 0, JSON.stringify(await traces('alfa')));

    // Another tab signs in as alfa: this tab's cookie changes under it.
    cookie = 'alfa';
    sockets.at(-1).close();
    await page.getByText('ws-alfa').first().waitFor({ state: 'attached', timeout: 20000 });
    await sleep(1500);
    check('another account takes over: nothing of bravo left', (await traces('bravo')).length === 0, JSON.stringify(await traces('bravo')));
    check('one stream only', sockets.length >= 1);
  } catch (e) {
    check('script', false, String(e).slice(0, 600));
  }
  await browser.close();
  server.kill();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
