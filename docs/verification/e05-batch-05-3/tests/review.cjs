// E05 batch 5.3: what the independent review found, each held to by a scenario that failed before
// the fix (run.sh fake review.cjs). All output is synthetic.
const { chromium } = require('playwright-core');
const OUT = process.env.SHOTS, BASE = 'http://127.0.0.1:3919';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d === '' ? '' : ' - ' + d}`); };
const until = async (what, fn, ms = 40000, step = 100) => {
  for (const t0 = Date.now(); Date.now() - t0 < ms;) {
    const v = await fn().catch(() => null);
    if (v) return v;
    await sleep(step);
  }
  throw new Error('timeout ' + what);
};
const GET = '**/terminal?after=*';

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  await context.addInitScript(() => {
    const Real = window.WebSocket;
    window.__ws = [];
    window.WebSocket = class extends Real {
      constructor(url, protocols) { super(url, protocols); window.__ws.push(this); }
    };
  });
  const page = await context.newPage();
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    try { return await r.json(); } catch { return null; }
  }, [m, p, body]);
  await page.goto(BASE + '/');
  await page.fill('input[autocomplete=username]', 'owner');
  await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
  await page.click('button[type=submit]');
  await page.waitForSelector('select[aria-label=Workspace]');
  const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).id;
  let n = 0;
  const make = async (prompt, finish = true) => {
    const s = await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: `e053-review-${++n}` });
    if (finish) await until('over', async () => (await api('GET', `/sessions/${s.id}`)).attempts[0].terminal, 60000, 250);
    return s.id;
  };
  const status = () => page.locator('[data-terminal-status]').getAttribute('data-terminal-status');
  const rows = () => page.locator('[data-terminal-screen] .xterm-rows').innerText();
  const row = (sid) => page.locator(`[data-terminal-row="${sid}"]`);
  const select = async (sid) => { await row(sid).click(); await page.locator(`[data-terminal-row="${sid}"][aria-current=true]`).waitFor(); };
  const toTerminal = async () => { await page.getByRole('tab', { name: /Terminal/ }).click(); await page.locator('[data-terminal-workspace]').waitFor(); };
  const tool = (name) => page.getByRole('toolbar', { name: 'Alat terminal' }).getByRole('button', { name, exact: true });
  const sockets = () => page.evaluate(() => window.__ws.filter((s) => s.url.includes('/ws/terminal') && s.readyState < 2).length);
  const answer = async (route, over) => route.fulfill({ json: { ...(await (await route.fetch()).json()), ...over } });
  const output = (seq, text) => ({ seq, at_ms: 1, kind: 'output', shell_id: 'z', call_id: 'z', text });
  const scenario = async (name, fn) => {
    if (process.env.ONLY && !process.env.ONLY.split(',').some((o) => name.startsWith(o))) return;
    console.log(`--- ${name}`);
    try { await fn(); } catch (e) { check(`${name}: finished`, false, String(e).split('\n').slice(0, 5).join(' | ')); }
    await page.unrouteAll({ behavior: 'ignoreErrors' }).catch(() => {});
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(BASE + '/');
    await page.waitForSelector('select[aria-label=Workspace]');
  };
  const drip = await make('SH:drip');
  const fast = await make('SH:fast');

  await scenario('S2 more lines than the browser keeps', async () => {
    await toTerminal(); await select(drip);
    await until('complete', async () => (await status()) === 'complete');
    await page.route(GET, (route) => answer(route, {
      state: 'complete', records: [output(1, [...Array(7000).keys()].map((i) => `row ${i}`).join('\n') + '\n')],
      first_seq: 1, last_seq: 1, next_after: 1, has_more: false, truncated: false,
    }));
    await select(fast);
    await until('last row', async () => (await rows()).includes('row 6999'));
    await sleep(500);
    check('S2 lines dropped by the browser are said', (await page.locator('[data-terminal-missing]').count()) === 1 && (await status()) === 'truncated', await status());
  });

  await scenario('S3 a read that is never answered', async () => {
    let held = false;
    await page.route(GET, async (route) => {
      if (held) return route.continue();
      held = true;
    });
    await toTerminal(); await select(drip);
    await until('read again', async () => (await status()) === 'complete', 30000);
    check('S3 a stalled read is given up and repeated', true);
  });

  await scenario('S4 leaving before the output is loaded', async () => {
    await page.setViewportSize({ width: 1440, height: 420 });
    await toTerminal(); await select(drip);
    await until('end', async () => (await rows()).includes('LINE-29'));
    await page.locator('[data-terminal-screen] textarea').focus();
    await page.keyboard.press('Home');
    await until('top', async () => (await rows()).includes('LINE-00'), 5000);
    await select(fast);
    await until('fast', async () => (await rows()).includes('FAST-ONE'));
    let release;
    const gate = new Promise((r) => (release = r));
    await page.route(GET, async (route) => {
      if (!route.request().url().includes(drip)) return route.continue();
      await gate;
      await route.continue().catch(() => {});
    });
    await select(drip); await sleep(300);
    await select(fast); await sleep(300);
    release();
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await select(drip);
    await sleep(1500);
    check('S4 the reading place survives a visit that did not load', (await rows()).includes('LINE-00'), (await rows()).split('\n')[0]);
  });

  await scenario('M4 selecting text while output arrives', async () => {
    const live = await make('SH:drip', false);
    await toTerminal(); await row(live).waitFor(); await select(live);
    await until('lines', async () => (await rows()).includes('LINE-03'));
    await tool('Tampilan teks biasa').click();
    const plain = page.locator('[data-terminal-plain]');
    await plain.evaluate((e) => { const r = document.createRange(); r.setStart(e.firstChild, 0); r.setEnd(e.firstChild, 7); const s = getSelection(); s.removeAllRanges(); s.addRange(r); });
    await sleep(1800);
    check('M4 a selection in the text view survives new output', (await page.evaluate(() => String(getSelection()))) === 'LINE-00', await page.evaluate(() => String(getSelection())));
    await page.evaluate(() => getSelection().removeAllRanges());
    await until('caught up', async () => (await plain.textContent()).includes('LINE-29'), 20000);
    check('M4 the text view catches up once nothing is selected', true);
  });

  await scenario('S1 access refused while output is still being drawn', async () => {
    await toTerminal(); await select(drip);
    await until('complete', async () => (await status()) === 'complete');
    let reads = 0;
    const heavy = ('\u001b[31mPENDING\u001b[32m output \u001b[0m'.repeat(20) + '\n').repeat(150);
    await page.route(GET, async (route) => {
      reads += 1;
      if (reads > 1) return route.fulfill({ status: 403, json: { error_code: 'FORBIDDEN', error: 'FORBIDDEN' } });
      const records = [...Array(150).keys()].map((i) => output(i + 1, heavy));
      await answer(route, { state: 'live', records, first_seq: 1, last_seq: 300, next_after: 150, has_more: true, truncated: false });
    });
    await select(fast);
    await until('denied', async () => (await status()) === 'denied', 30000, 20);
    await sleep(4000);
    check('S1 nothing is drawn after the refusal', !(await page.locator('[data-terminal-screen]').innerText()).includes('PENDING'));
  });

  await scenario('B1 the stream closes while access is being confirmed', async () => {
    const wait = await make('SH:wait', false);
    await toTerminal(); await row(wait).waitFor(); await select(wait);
    await until('holding', async () => (await rows()).includes('HOLDING') && (await sockets()) === 1);
    let held = false;
    await page.route(GET, async (route) => {
      if (held) return route.continue();
      held = true;
      await page.evaluate(() => window.__ws.filter((s) => s.url.includes('/ws/terminal')).forEach((s) => s.close()));
      await sleep(2500);
      await route.continue().catch(() => {});
    });
    await until('recheck held', async () => held, 15000);
    await sleep(6000);
    check('B1 the stream is opened again', (await sockets()) === 1 && (await status()) === 'receiving', `${await sockets()} sockets, ${await status()}`);
    await api('POST', `/sessions/${wait}/cancel`, {});
    await until('cancelled', async () => (await api('GET', `/sessions/${wait}`)).status === 'cancelled', 60000, 250);
  });

  await scenario('S5 the terminal code cannot be loaded', async () => {
    // A page that has not opened the Terminal yet: the view it restores is another one.
    await page.getByRole('tab', { name: /Office/ }).click();
    await sleep(500);
    await page.reload();
    await page.waitForSelector('select[aria-label=Workspace]');
    await page.route('**/assets/TerminalWorkspace-*.js', (route) => route.abort());
    await page.getByRole('tab', { name: /Terminal/ }).click();
    await sleep(1500);
    check('S5 the rest of the app stays', (await page.getByRole('tablist', { name: 'Primary workspace modes' }).count()) === 1);
    check('S5 it says the view could not be loaded', (await page.getByRole('alert').filter({ hasText: /Terminal gagal dimuat/ }).count()) === 1);
    await page.getByRole('tab', { name: /Office/ }).click().catch(() => {});
    check('S5 other views still open', (await page.locator('[data-terminal-workspace]').count()) === 0);
  });

  await browser.close();
  console.log(`\n${count - bad}/${count} passed`);
  process.exit(bad ? 1 : 0);
})();
