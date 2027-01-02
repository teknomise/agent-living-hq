// E05 batch 5.4.1 in real Chrome against the built UI, Control Plane, Executor and SurrealDB with the
// deterministic runtime of the backend tests (../../e05-batch-05-4/tests/run.sh fake
// ../../e05-batch-05-4-1/tests/password.cjs). Every password is made up and contains "synth".
// What is checked is what reaches the browser (HTTP bodies and WebSocket frames), then what is drawn.
const { chromium } = require('playwright-core');
const fs = require('fs');
const OUT = process.env.SHOTS, BASE = 'http://127.0.0.1:3919';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d === '' ? '' : ' - ' + d}`); };
const until = async (what, fn, ms = 60000, step = 200) => {
  for (const t0 = Date.now(); Date.now() - t0 < ms;) {
    const v = await fn().catch(() => null);
    if (v) return v;
    await sleep(step);
  }
  throw new Error('timeout ' + what);
};
const VALUES = ['synthsandi', 'synth sandi', 'synth kutip', 'kutip\\"', 'synthtunggal', 'synthshell', 'synthequal', 'synthsingle'];
const raw = (text) => VALUES.filter((v) => text.includes(v));
const SENTENCES = ['Use --password to log in.', 'Gunakan opsi --password untuk masuk.', 'option to log in.'];
const CUT = 'Transkrip tersimpan tidak lengkap';

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const errors = [], payloads = [], frames = [];
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, acceptDownloads: true });
  const page = await context.newPage();
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('response', async (r) => {
    const path = new URL(r.url()).pathname;
    if (!path.startsWith('/api/')) return;
    try { payloads.push({ path, text: await r.text() }); } catch { /* gone with the page */ }
  });
  page.on('websocket', (ws) => ws.on('framereceived', (f) => frames.push({ path: new URL(ws.url()).pathname, text: String(f.payload) })));
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    try { return await r.json(); } catch { return null; }
  }, [m, p, body]);
  const ready = () => page.waitForSelector('select[aria-label=Workspace]', { timeout: 30000 });
  const over = (sid) => until('the attempt over', async () => { const s = await api('GET', `/sessions/${sid}`); return s.attempts?.[0]?.terminal ? s : null; }, 120000);
  const view = async (tab, sid) => {
    await sleep(900);
    await page.evaluate(([tab, sessionId]) => sessionStorage.setItem('ahq.ui.v1', JSON.stringify({ tab, sessionId })), [tab, sid]);
    await page.reload();
    await ready();
    await sleep(1200);
    // Multi has its own panels: the session is put in one.
    if (tab === 'multi-agent' && !(await page.locator(`[data-panel-session="${sid}"]`).count())) {
      await page.getByRole('button', { name: /Pilih sesi/ }).first().click();
      await page.locator(`[data-pick="${sid}"]`).click();
      await page.locator(`[data-panel-session="${sid}"]`).waitFor();
      await sleep(1200);
    }
  };
  const shown = () => page.evaluate(() => document.body.innerText + [...document.querySelectorAll('textarea,input')].map((e) => e.value).join(' '));
  const expandTools = async () => {
    for (const b of await page.getByRole('button', { name: /aktivitas tool/ }).all()) {
      if ((await b.getAttribute('aria-expanded')) === 'false') await b.click().catch(() => {});
    }
    for (const b of await page.locator('[data-conversation] button[aria-expanded="false"]').all()) await b.click().catch(() => {});
    await sleep(500);
  };
  const shot = async (name) => { await sleep(500); await page.screenshot({ path: `${OUT}/${name}.png` }); };

  try {
    await page.goto(BASE + '/');
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await ready();
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).id;
    let n = 0;
    const make = async (prompt) => {
      const made = await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: `e0541-${Date.now()}-${++n}` });
      if (!made?.id) throw new Error('create: ' + JSON.stringify(made));
      return made.id;
    };

    // Passwords, watched while they are said.
    const first = await make('SH:fast');
    await over(first);
    await view('communication', first);
    const sid = await make('SH:passopt PASSOPT');
    await view('communication', sid);
    const seen = [];
    await until('the run over', async () => {
      seen.push(await shown());
      return (await api('GET', `/sessions/${sid}`)).attempts?.[0]?.terminal;
    }, 90000, 150);
    check('LIVE Comms never shows a password while the words arrive', seen.every((t) => raw(t).length === 0), `${seen.length} looks ${raw(seen.join(' ')).join()}`);

    for (const [tab, name] of [['communication', 'Comms'], ['office', 'Office'], ['multi-agent', 'Multi']]) {
      await view(tab, sid);
      await expandTools();
      const text = await shown();
      // The session is really on screen, with the marks where the values were.
      const there = text.includes('disensor');
      check(`HISTORY ${name} shows no password`, there && raw(text).length === 0, there ? raw(text).join() : 'the session is not shown');
      if (name === 'Comms') {
        check('HISTORY the sentences that name the option stay readable', SENTENCES.every((s) => text.includes(s)) && text.includes('disensor'), SENTENCES.filter((s) => !text.includes(s)).join(' | '));
        await shot('01-comms-password');
        await page.getByRole('button', { name: 'Management menu' }).click();
        const [download] = await Promise.all([page.waitForEvent('download'), page.getByText('Export transcript JSON').click()]);
        const file = fs.readFileSync(await download.path(), 'utf8');
        check('HISTORY the exported transcript carries no password', file.includes('disensor') && raw(file).length === 0, raw(file).join());
      }
    }
    await view('terminal', sid);
    await page.locator('[data-terminal-status="complete"]').waitFor({ timeout: 60000 });
    await page.getByRole('button', { name: 'Tampilan teks biasa' }).click();
    const printed = await shown();
    check('HISTORY Terminal shows no password a command printed', printed.includes('plain words stay') && raw(printed).length === 0, raw(printed).join());
    await shot('02-terminal-password');
    // The Terminal while a command runs: its own stream carries the printed passwords.
    const running = await make('SH:drip SH:passopt');
    await view('terminal', running);
    await over(running);
    await page.locator('[data-terminal-status="complete"]').waitFor({ timeout: 60000 });
    await page.getByRole('button', { name: 'Tampilan teks biasa' }).click();
    const streamed = await shown();
    check('LIVE Terminal shows no password a command printed', streamed.includes('plain words stay') && raw(streamed).length === 0, raw(streamed).join());
    check('LIVE the terminal stream was looked at', frames.some((f) => f.path === '/api/ws/terminal' && f.text.includes('disensor')));
    for (const path of [`/sessions/${sid}`, '/sessions', `/sessions/${sid}/continuity`, '/attention']) await api('GET', path);

    // More than is kept: said in every view.
    const vast = await make('VAST');
    const done = await over(vast);
    check('CUT the server says the transcript is cut', done.attempts[0].output_truncated === true);
    for (const [tab, name] of [['communication', 'Comms'], ['office', 'Office'], ['multi-agent', 'Multi']]) {
      await view(tab, vast);
      await until(`the mark in ${name}`, async () => (await shown()).includes(CUT), 30000).catch(() => {});
      check(`CUT ${name} says the transcript is not complete`, (await shown()).includes(CUT));
      if (name === 'Comms') await shot('03-comms-cut');
    }
    const big = await make('SH:big');
    await over(big);
    await view('terminal', big);
    await page.locator('[data-terminal-missing]').waitFor({ timeout: 60000 });
    const mark = await page.locator('[data-terminal-missing]').innerText();
    check('CUT Terminal says output is missing', /terpotong|tidak lengkap/.test(mark), mark.replace(/\n/g, ' | '));
    await page.getByRole('button', { name: 'Tampilan teks biasa' }).click();
    check('CUT the mark stays in the plain text view', (await page.locator('[data-terminal-missing]').count()) === 1);
    await shot('04-terminal-cut');
  } catch (e) {
    check('run', false, String(e).slice(0, 500));
    await shot('fail').catch(() => {});
  }

  const leakedHttp = payloads.filter((p) => raw(p.text).length).map((p) => `${p.path}:${raw(p.text)}`);
  const leakedWs = frames.filter((f) => raw(f.text).length).map((f) => `${f.path}:${raw(f.text)}`);
  console.log('MEASURE payloads', JSON.stringify({ http: payloads.length, frames: frames.length, by_socket: Object.fromEntries(['/api/ws', '/api/ws/workspace', '/api/ws/terminal'].map((k) => [k, frames.filter((f) => f.path === k).length])) }));
  check('PAYLOAD no HTTP answer carries a password', payloads.length > 20 && leakedHttp.length === 0, leakedHttp.slice(0, 4).join(' '));
  check('PAYLOAD no WebSocket frame carries a password', leakedWs.length === 0 && ['/api/ws', '/api/ws/workspace', '/api/ws/terminal'].every((k) => frames.some((f) => f.path === k)), leakedWs.slice(0, 4).join(' '));
  check('no page error', errors.length === 0, errors.slice(0, 3).join(' | '));
  await browser.close();
  console.log(`\n${count - bad}/${count} passed`);
  process.exit(bad ? 1 : 0);
})();
