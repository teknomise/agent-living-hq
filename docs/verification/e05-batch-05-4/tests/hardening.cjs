// E05 batch 5.4 in real Chrome against the built UI, Control Plane, Executor and SurrealDB with the
// deterministic runtime of the backend tests (run.sh fake hardening.cjs). Every credential is made
// up and contains SYNTH. What is checked is the payload that reaches the browser (HTTP bodies and
// WebSocket frames), not only what is drawn.
const { chromium } = require('playwright-core');
const { spawnSync } = require('child_process');
const fs = require('fs');
const C = process.env.AHQ_C, OUT = process.env.SHOTS, BASE = 'http://127.0.0.1:3919';
const OWNER = ['owner', 'r4-synthetic-owner-pass'];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function sql(q) {
  const r = spawnSync('docker', ['exec', '-i', C, '/bin2/surreal', 'sql', '-e', 'ws://127.0.0.1:18002', '-u', 'root', '-p', 'r4-synthetic', '--ns', 'r4', '--db', 'r4', '--json', '--hide-welcome'], { input: q + '\n', encoding: 'utf8' });
  if (r.status !== 0) throw new Error('sql ' + r.stderr);
  return r.stdout.trim() ? JSON.parse(r.stdout.trim().split('\n').pop()) : null;
}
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
// What must never be in anything the browser receives, and in nothing it shows.
const RAW = ['SYNTH', 'U1lOVEg', '\\u001b]', '\\u009b', '\u001b]', '\u202e'];
const raw = (text) => RAW.filter((m) => text.includes(m));

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const errors = [], payloads = [], frames = [], closed = [], writes = [];
  const watch = (page) => {
    page.on('pageerror', (e) => errors.push(String(e)));
    page.on('response', async (r) => {
      const path = new URL(r.url()).pathname;
      if (!path.startsWith('/api/')) return;
      try { payloads.push({ path, text: await r.text() }); } catch { /* gone with the page */ }
    });
    page.on('request', (r) => { if (r.method() !== 'GET') writes.push(`${r.method()} ${new URL(r.url()).pathname}`); });
    page.on('websocket', (ws) => {
      ws.on('framereceived', (f) => frames.push({ at: Date.now(), path: new URL(ws.url()).pathname, text: String(f.payload) }));
      ws.on('close', () => closed.push({ at: Date.now(), path: new URL(ws.url()).pathname }));
    });
    return page;
  };
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, acceptDownloads: true });
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: BASE });
  const page = watch(await context.newPage());
  const api = (m, p, body, on = page) => on.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    let parsed = null;
    try { parsed = await r.json(); } catch { /* none */ }
    return { status: r.status, body: parsed };
  }, [m, p, body]);
  const ready = (p = page) => p.waitForSelector('select[aria-label=Workspace]', { timeout: 30000 });
  const signIn = async (p = page) => {
    await p.fill('input[autocomplete=username]', OWNER[0]);
    await p.fill('input[type=password]', OWNER[1]);
    await p.click('button[type=submit]');
    await ready(p);
  };
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const over = (sid, k = 1) => until(`attempt ${k} over`, async () => { const s = await get(sid); return s.attempts?.length >= k && s.attempts[k - 1].terminal ? s : null; }, 90000, 250);
  let w, other, n = 0;
  const id = () => `e054-hard-${String(++n).padStart(4, '0')}`;
  const make = async (prompt, finish = true, workspace = w) => {
    const made = await api('POST', '/sessions', { workspace_id: workspace, prompt, client_request_id: id() });
    if (!made.body?.id) throw new Error('create: ' + JSON.stringify(made.body));
    if (finish) await over(made.body.id);
    return made.body.id;
  };
  const say = async (sid, prompt) => {
    const sent = await api('POST', `/sessions/${sid}/messages`, { prompt, client_request_id: id() });
    if (sent.status >= 300) throw new Error('message: ' + JSON.stringify(sent.body));
  };
  const view = async (tab, sid, p = page) => {
    // A page that has just signed in still writes what it shows; that would undo the choice below.
    await sleep(900);
    await p.evaluate(([tab, sessionId]) => sessionStorage.setItem('ahq.ui.v1', JSON.stringify({ tab, sessionId })), [tab, sid]);
    await p.reload();
    await ready(p);
    await sleep(900);
  };
  const tool = (name, p = page) => p.getByRole('toolbar', { name: 'Alat terminal' }).getByRole('button', { name, exact: true });
  const status = (p = page) => p.locator('[data-terminal-status]');
  const complete = (p = page) => p.locator('[data-terminal-status="complete"]').waitFor({ timeout: 60000 });
  const shown = (p = page) => p.evaluate(() => document.body.innerText + [...document.querySelectorAll('textarea,input')].map((e) => e.value).join(' '));
  const attemptShown = async () => {
    const a = await page.locator('[data-terminal]').getAttribute('data-terminal-attempt');
    return Number(a.split('-a').pop());
  };
  const expandTools = async () => {
    for (const b of await page.getByRole('button', { name: /aktivitas tool/ }).all()) {
      if ((await b.getAttribute('aria-expanded')) === 'false') await b.click().catch(() => {});
    }
    for (const b of await page.locator('[data-conversation] button[aria-expanded="false"]').all()) await b.click().catch(() => {});
    await sleep(500);
  };
  const plainCopy = async (p = page) => {
    await tool('Tampilan teks biasa', p).click();
    await p.locator('[data-terminal-plain]').evaluate((el) => { const r = document.createRange(); r.selectNodeContents(el); getSelection().removeAllRanges(); getSelection().addRange(r); });
    await sleep(300);
    await tool('Salin teks terpilih', p).click();
    await sleep(300);
    const text = await p.evaluate(() => navigator.clipboard.readText());
    await p.evaluate(() => getSelection().removeAllRanges());
    await tool('Tampilan teks biasa', p).click();
    return text;
  };
  const shot = async (name, p = page) => { await sleep(500); await p.screenshot({ path: `${OUT}/${name}.png` }); };
  const scenario = async (name, fn) => {
    if (process.env.ONLY && !process.env.ONLY.split(',').some((o) => name.startsWith(o))) return;
    console.log(`--- ${name}`);
    try { await fn(); } catch (e) {
      check(`${name}: finished`, false, String(e).split('\n').slice(0, 8).join(' | '));
      await shot(`fail-${name.split(' ')[0]}`).catch(() => {});
      sql(`UPDATE workspace SET owner_principal='owner' WHERE name='e07-ws';`);
      await page.goto(BASE + '/').catch(() => {});
      await ready().catch(() => signIn()).catch(() => {});
    }
  };

  try {
    await page.goto(BASE + '/');
    await signIn();
    w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    other = (await api('POST', '/workspaces', { name: 'e07-other' })).body.id;

    await scenario('LEAK live and afterwards in every mode', async () => {
      const first = await make('SH:fast');
      await view('communication', first);
      // Opened while it runs: the stream, the snapshot and the deltas.
      const sid = await make('SH:secret SH:evil SH:secretcmd CHATLEAK', false);
      await view('communication', sid);
      await over(sid);
      await sleep(1500);
      await expandTools();
      const comms = await shown();
      check('LEAK Comms shows the conversation, without a credential', comms.includes('The key is') && comms.includes('disensor') && comms.includes('basic understanding') && raw(comms).length === 0, raw(comms).join());
      await shot('01-comms-censored');
      // The export of the transcript: what the interface holds.
      await page.getByRole('button', { name: 'Management menu' }).click();
      const item = page.getByText('Export transcript JSON');
      const [download] = await Promise.all([page.waitForEvent('download'), item.first().click()]);
      const file = fs.readFileSync(await download.path(), 'utf8');
      check('LEAK the exported transcript carries no credential', file.length > 200 && file.includes('disensor') && raw(file).length === 0, `${file.length} bytes ${raw(file).join()}`);
      await page.keyboard.press('Escape');

      for (const tab of ['office', 'multi-agent']) {
        await view(tab, sid);
        if (tab === 'multi-agent') await expandTools();
        const text = await shown();
        check(`LEAK ${tab} shows no credential`, raw(text).length === 0, raw(text).join());
      }
      await view('terminal', sid);
      await page.locator(`[data-terminal-row="${sid}"][aria-current=true]`).waitFor();
      await complete();
      await sleep(600);
      const copied = await plainCopy();
      check('LEAK what is copied from the terminal carries no credential', copied.includes('plain words stay') && copied.includes('disensor') && raw(copied).length === 0, raw(copied).join());
      await page.locator('[data-terminal-workspace] button[aria-expanded="false"]', { hasText: 'Perintah' }).click();
      const text = await shown();
      check('LEAK the terminal view shows no credential, its commands neither', raw(text).length === 0, raw(text).join());
      await shot('02-terminal-censored');

      for (const path of [`/sessions/${sid}`, '/sessions', `/sessions/${sid}/continuity`, '/attention']) {
        const answer = await api('GET', path);
        check(`LEAK ${path.replace(sid, ':id')} is answered`, answer.status === 200, String(answer.status));
      }
      const phone = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true });
      await phone.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: BASE });
      const p = watch(await phone.newPage());
      await p.goto(BASE + '/');
      await signIn(p);
      await view('terminal', sid, p);
      await complete(p).catch(async (e) => {
        // What the phone shows instead, for whoever reads the log.
        await shot('fail-mobile', p);
        console.log('MOBILE', (await shown(p)).slice(0, 600).replace(/\n/g, ' | '));
        console.log('MOBILE-FRAMES', frames.filter((f) => f.path.endsWith('/ws/terminal')).slice(-2).map((f) => f.text.slice(0, 200)).join(' ## '));
        throw e;
      });
      const mobile = await plainCopy(p);
      check('LEAK mobile: what is copied carries no credential', mobile.includes('plain words stay') && raw(mobile).length === 0, raw(mobile).join());
      await shot('03-mobile-terminal', p);
      await phone.close();
      // A login replaces the one before it: this page signs in again.
      await page.goto(BASE + '/');
      await page.locator('input[type=password], select[aria-label=Workspace]').first().waitFor();
      if (await page.locator('input[type=password]').count()) await signIn();
    });

    await scenario('STATUS execution and commands are told apart', async () => {
      const good = await make('SH:fast');
      await view('terminal', good);
      await complete();
      check('STATUS all commands succeeded', (await status().innerText()) === 'Eksekusi berakhir · Semua perintah berhasil', await status().innerText());
      await shot('04-status-success');
      const mixed = await make('SH:exit3 SH:fast');
      await view('terminal', mixed);
      await complete();
      check('STATUS one command failed, the session is not called failed', (await status().innerText()) === 'Eksekusi berakhir · 1 perintah gagal' && (await page.locator('[data-header-status]').innerText()) === 'Selesai', `${await status().innerText()} | ${await page.locator('[data-header-status]').innerText()}`);
      await page.locator('[data-terminal-workspace] button', { hasText: 'Perintah (' }).click();
      check('STATUS the failed command names its exit code', (await page.locator('[data-terminal-commands]').innerText()).includes('Perintah gagal (exit 3)'));
      await shot('05-status-one-failed');
    });

    await scenario('ATTEMPT follow, hold and announce', async () => {
      const sid = await make('SH:fast');
      await view('terminal', sid);
      await complete();
      await say(sid, 'SH:drip');
      await until('followed', async () => (await attemptShown()) === 2, 20000);
      check('ATTEMPT a reader at the latest is taken to the new one', true);
      await over(sid, 2);
      await complete();
      // Searching: the reader is in the middle of something.
      await tool('Cari teks').click();
      await page.getByRole('textbox', { name: 'Teks yang dicari' }).fill('LINE-07');
      await sleep(400);
      await say(sid, 'SH:fast');
      await page.locator('[data-terminal-newer]').waitFor({ timeout: 20000 });
      check('ATTEMPT a reader who searches stays, and is told', (await attemptShown()) === 2 && (await page.getByRole('search').count()) === 1);
      await shot('06-newer-attempt');
      await page.locator('[data-terminal-newer] button').click();
      await until('latest', async () => (await attemptShown()) === 3, 5000);
      check('ATTEMPT the notice opens the new one and goes', (await page.locator('[data-terminal-newer]').count()) === 0);
      await over(sid, 3);
      await page.getByRole('combobox', { name: 'Pilih attempt' }).selectOption({ index: 0 });
      await until('first', async () => (await attemptShown()) === 1, 5000);
      check('ATTEMPT choosing an old one by hand announces nothing', (await page.locator('[data-terminal-newer]').count()) === 0);
      await say(sid, 'SH:fast');
      await page.locator('[data-terminal-newer]').waitFor({ timeout: 20000 });
      check('ATTEMPT an old one chosen by hand is kept when a new one starts', (await attemptShown()) === 1);
      await over(sid, 4);
    });

    await scenario('HISTORY the first line is there whenever the viewer is opened', async () => {
      const sid = await make('SH:drip', false);
      const missing = [];
      for (const wait of [0, 700, 2500]) {
        await sleep(wait);
        await view('terminal', sid);
        await until('some', async () => (await page.locator('[data-terminal-screen] .xterm-rows').innerText()).includes('LINE-'), 30000);
        await tool('Tampilan teks biasa').click();
        const text = await page.locator('[data-terminal-plain]').textContent();
        if (!text.startsWith('LINE-00')) missing.push(text.slice(0, 20));
        await tool('Tampilan teks biasa').click();
      }
      await over(sid);
      await complete();
      await tool('Tampilan teks biasa').click();
      const text = await page.locator('[data-terminal-plain]').textContent();
      const lines = [...Array(30).keys()].map((i) => `LINE-${String(i).padStart(2, '0')}`);
      check('HISTORY every line once, from the first, whenever it was opened', missing.length === 0 && lines.every((l) => text.split(l).length === 2), missing.join('|'));
    });

    await scenario('REVOKE a running viewer', async () => {
      const kept = await make('SH:fast', true, other);
      const sid = await make('SH:wait', false);
      await view('terminal', sid);
      await until('holding', async () => (await page.locator('[data-terminal-screen] .xterm-rows').innerText()).includes('HOLDING'), 30000);
      await tool('Cari teks').click();
      await page.getByRole('textbox', { name: 'Teks yang dicari' }).fill('HOLDING');
      await tool('Tutup pencarian').click().catch(() => {});
      await tool('Tampilan teks biasa').click();
      await page.locator('[data-terminal-plain]').evaluate((el) => { const r = document.createRange(); r.selectNodeContents(el); getSelection().addRange(r); });
      const t0 = Date.now();
      sql(`UPDATE workspace SET owner_principal='nobody' WHERE name='e07-ws';`);
      await until('cleared', async () => !(await shown()).includes('HOLDING'), 20000, 20);
      const cleared = Date.now() - t0;
      await sleep(3000);
      // Either the server says so first, or the page already knew from the workspace news and shut
      // the socket itself. How fast the server stops on its own is measured in tests/terminal.rs.
      const told = frames.find((f) => f.at >= t0 && f.path.endsWith('/ws/terminal') && f.text.includes('"revoked"'));
      const shut = closed.find((c) => c.at >= t0 && c.path.endsWith('/ws/terminal'));
      const sent = frames.filter((f) => f.at >= t0 && f.path.endsWith('/ws/terminal') && f.text.includes('"records"'));
      console.log('MEASURE revoke-live', JSON.stringify({ server_told_ms: told ? told.at - t0 : null, socket_shut_ms: shut ? shut.at - t0 : null, screen_clear_ms: cleared }));
      check('REVOKE the terminal stream ends and no output follows', Boolean(told || shut) && sent.length === 0, `${sent.length} records frames`);
      check('REVOKE buffer, plain text and selection are gone', cleared < 5000 && (await page.locator('[data-terminal-plain]').count()) === 0 && (await page.evaluate(() => String(getSelection()))) === '', `${cleared} ms`);
      await sleep(3000);
      check('REVOKE nothing brings it back', !(await shown()).includes('HOLDING'));
      await shot('07-revoked');
      check('REVOKE the other workspace stays readable', (await api('GET', `/sessions/${kept}`)).status === 200);
      await page.locator(`[data-terminal-row="${kept}"]`).click();
      await complete();
      check('REVOKE and its terminal works', (await page.locator('[data-terminal-screen] .xterm-rows').innerText()).includes('FAST-ONE'));
      sql(`UPDATE workspace SET owner_principal='owner' WHERE name='e07-ws';`);
    });

    await scenario('REVOKE a finished viewer', async () => {
      const sid = await make('SH:exit3');
      await view('terminal', sid);
      await complete();
      const times = [];
      for (let i = 0; i < 3; i++) {
        if (i) { await view('terminal', sid); await complete(); await sleep(i * 1700); }
        const t0 = Date.now();
        sql(`UPDATE workspace SET owner_principal='nobody' WHERE name='e07-ws';`);
        await until('cleared', async () => !(await shown()).includes('boom'), 20000, 20);
        times.push(Date.now() - t0);
        sql(`UPDATE workspace SET owner_principal='owner' WHERE name='e07-ws';`);
        await sleep(2500);
      }
      console.log('MEASURE revoke-finished screen_clear_ms', JSON.stringify(times));
      check('REVOKE a finished output leaves the screen soon after', Math.max(...times) < 11000, times.join(', '));
    });

    await scenario('LOGOUT in another tab takes the viewer down', async () => {
      const sid = await make('SH:exit3');
      await view('terminal', sid);
      await complete();
      await tool('Tampilan teks biasa').click();
      const second = watch(await context.newPage());
      await second.goto(BASE + '/');
      await ready(second);
      const t0 = Date.now();
      await second.getByRole('button', { name: 'Logout' }).click();
      await until('cleared', async () => !(await shown()).includes('boom'), 20000, 20);
      console.log('MEASURE logout screen_clear_ms', Date.now() - t0);
      check('LOGOUT nothing of the output stays on the other tab', (await page.locator('[data-terminal]').count()) === 0);
      const refused = await until('refused', async () => {
        const r = await api('GET', `/sessions/${sid}/attempts/${sid}-a1/terminal?after=0`);
        return r.status === 401 ? r : null;
      }, 10000, 50).catch(() => null);
      console.log('MEASURE logout server_refuses_ms', Date.now() - t0);
      check('LOGOUT the server refuses afterwards', Boolean(refused));
      await sleep(3000);
      check('LOGOUT a late answer brings nothing back', !(await shown()).includes('boom'));
      await shot('08-logged-out');
      await second.close();
    });
  } catch (e) {
    check('run', false, String(e).slice(0, 400));
    await shot('fail-run').catch(() => {});
  }

  // Everything the browser received in all of the above.
  const leakedHttp = payloads.filter((p) => raw(p.text).length).map((p) => `${p.path}:${raw(p.text)}`);
  const leakedWs = frames.filter((f) => raw(f.text).length).map((f) => `${f.path}:${raw(f.text)}`);
  console.log('MEASURE payloads', JSON.stringify({ http: payloads.length, http_bytes: payloads.reduce((a, p) => a + p.text.length, 0), frames: frames.length, frame_bytes: frames.reduce((a, f) => a + f.text.length, 0), by_socket: Object.fromEntries(['/api/ws', '/api/ws/workspace', '/api/ws/terminal'].map((k) => [k, frames.filter((f) => f.path === k).length])) }));
  check('PAYLOAD no HTTP answer carries raw output', payloads.length > 50 && leakedHttp.length === 0, leakedHttp.slice(0, 4).join(' '));
  check('PAYLOAD no WebSocket frame carries raw output', frames.length > 20 && leakedWs.length === 0, leakedWs.slice(0, 4).join(' '));
  check('PAYLOAD all three streams were looked at', ['/api/ws', '/api/ws/workspace', '/api/ws/terminal'].every((k) => frames.some((f) => f.path === k)));
  check('no terminal input leaves the page', !writes.some((x) => /terminal/.test(x)), writes.filter((x) => /terminal/.test(x)).join());
  check('no page error', errors.length === 0, errors.slice(0, 3).join(' | '));
  await browser.close();
  console.log(`\n${count - bad}/${count} passed`);
  process.exit(bad ? 1 : 0);
})();
