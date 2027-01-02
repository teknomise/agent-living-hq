// E05 batch 5.4 over REAL OpenCode 2.5.1 on its free route (run.sh real real.cjs). First a timed run
// that is not filmed: delay to the screen by one clock, and every line from the first when the viewer
// is opened late. Then the walkthrough of the ten steps of the directive, filmed as the browser
// paints it. The commands are harmless and everything shown is made up.
const { chromium } = require('playwright-core');
const fs = require('fs');
const OUT = process.env.SHOTS, BASE = 'http://127.0.0.1:3919';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d === '' ? '' : ' - ' + d}`); };
const pct = (values, p) => { const v = [...values].sort((a, b) => a - b); return v.length ? v[Math.min(v.length - 1, Math.floor(v.length * p))] : null; };

const INIT = () => {
  window.__got = {};
  window.__shown = {};
  window.__ws = [];
  const Real = window.WebSocket;
  window.WebSocket = class extends Real {
    constructor(url, protocols) {
      super(url, protocols);
      window.__ws.push(this);
      if (String(url).includes('/ws/terminal')) {
        this.addEventListener('message', (e) => {
          const at = Date.now();
          for (const m of String(e.data).matchAll(/T(\d+) (\d{13})/g)) window.__got[m[1]] ??= at;
        });
      }
    }
  };
  new MutationObserver(() => {
    const rows = document.querySelector('[data-terminal-screen] .xterm-rows');
    if (!rows) return;
    const at = Date.now();
    for (const m of rows.textContent.matchAll(/T(\d+) (\d{13})/g)) window.__shown[m[1]] ??= [at, Number(m[2])];
  }).observe(document, { subtree: true, childList: true, characterData: true });
};

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
  await context.addInitScript(INIT);
  const page = await context.newPage();
  const errors = [], writes = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('request', (r) => { if (r.method() !== 'GET') writes.push(`${r.method()} ${new URL(r.url()).pathname}`); });
  await page.goto(BASE + '/');
  await page.fill('input[autocomplete=username]', 'owner');
  await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
  await page.click('button[type=submit]');
  await page.waitForSelector('select[aria-label=Workspace]');
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    try { return await r.json(); } catch { return null; }
  }, [m, p, body]);
  const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).id;
  const ask = (command) => `Use the shell tool once. Run exactly this command and nothing else, then reply OK: ${command}`;
  let n = 0;
  const make = async (command) => {
    const made = await api('POST', '/sessions', { workspace_id: w, prompt: ask(command), client_request_id: `e054-real-${Date.now()}-${++n}` });
    if (!made?.id) throw new Error('create: ' + JSON.stringify(made));
    return made.id;
  };
  /** Waits for the end of attempt k, answering the runtime when it asks to run a command. */
  const answered = new Set();
  const follow = async (sid, k = 1, during = async () => {}) => {
    for (const t0 = Date.now(); Date.now() - t0 < 180000;) {
      const s = await api('GET', `/sessions/${sid}`);
      for (const p of s.pending_permissions ?? []) {
        if (answered.has(p.id)) continue;
        answered.add(p.id);
        await api('POST', `/sessions/${sid}/permissions/${p.id}/reply`, { decision: 'once', attempt_id: p.attempt_id });
      }
      await during(s);
      if (s.attempts?.[k - 1]?.terminal) return s;
      await sleep(200);
    }
    throw new Error('the attempt did not end');
  };
  const tab = (name) => page.getByRole('tab', { name: new RegExp(name) }).first().click();
  const row = (sid) => page.locator(`[data-terminal-row="${sid}"]`);
  const rows = () => page.locator('[data-terminal-screen] .xterm-rows').innerText();
  const complete = () => page.locator('[data-terminal-status="complete"]').waitFor({ timeout: 45000 });
  const attemptShown = async () => Number((await page.locator('[data-terminal]').getAttribute('data-terminal-attempt')).split('-a').pop());
  const whole = async () => {
    await page.getByRole('button', { name: 'Tampilan teks biasa' }).click();
    const text = await page.locator('[data-terminal-plain]').textContent();
    await page.getByRole('button', { name: 'Tampilan teks biasa' }).click();
    return text;
  };
  const cdp = await context.newCDPSession(page);
  const metrics = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
  await cdp.send('Performance.enable');
  const openSockets = () => page.evaluate(() => window.__ws.filter((s) => s.url.includes('/ws/terminal') && s.readyState < 2).length);

  try {
    // Timed, not filmed.
    const timed = await make('for i in $(seq 1 30); do echo "T$i $(date +%s%3N)"; sleep 0.4; done');
    await tab('Terminal');
    await row(timed).click({ timeout: 30000 });
    const m0 = await metrics(), t0 = Date.now();
    let early = null;
    const ended = await follow(timed, 1, async (s) => {
      if (!early && !s.attempts?.[0]?.terminal && /T1 \d{13}/.test(await rows().catch(() => ''))) early = { phase: s.attempts[0].phase, lines: (await rows()).match(/T\d+ /g).length };
    });
    await complete();
    const m1 = await metrics(), wall = (Date.now() - t0) / 1000;
    const shown = await page.evaluate(() => window.__shown);
    const got = await page.evaluate(() => window.__got);
    const e2e = Object.values(shown).map(([at, printed]) => at - printed);
    const render = Object.entries(shown).filter(([k]) => got[k]).map(([k, [at]]) => at - got[k]);
    if (!e2e.length) {
      console.log('BLOCKED ' + JSON.stringify({ status: ended.status, failure: ended.lifecycle?.failure ?? ended.provider }));
      throw new Error('the runtime ran no command');
    }
    check('REAL the first line is in the browser before the command ends', Boolean(early) && early.lines < 30, JSON.stringify(early));
    check('REAL p95 from the printed line to the screen at most 1000 ms', pct(e2e, 0.95) <= 1000, `${pct(e2e, 0.95)} ms`);
    console.log('MEASURE real', JSON.stringify({
      model: ended.model,
      printed_to_screen_ms: { p50: pct(e2e, 0.5), p95: pct(e2e, 0.95), max: pct(e2e, 1), n: e2e.length },
      message_to_screen_ms: { p50: pct(render, 0.5), p95: pct(render, 0.95), max: pct(render, 1), n: render.length },
      main_thread_busy_percent: Number((((m1.TaskDuration - m0.TaskDuration) / wall) * 100).toFixed(1)),
      heap_mb: [Number((m0.JSHeapUsedSize / 1e6).toFixed(1)), Number((m1.JSHeapUsedSize / 1e6).toFixed(1))],
      seconds: Number(wall.toFixed(1)),
      terminal_sockets_open: await openSockets(),
    }));
    // History: opened afresh after the run, every line from the first.
    await page.reload();
    await row(timed).click({ timeout: 30000 });
    await complete();
    const text = await whole();
    const numbers = [...text.matchAll(/T(\d+) \d{13}/g)].map((m) => Number(m[1]));
    check('REAL after reopening, T1 to T30 are there once each and in order', numbers.join() === [...Array(30).keys()].map((i) => i + 1).join(), numbers.slice(0, 5).join());
    await page.locator('[data-terminal-screen] .xterm-screen').hover();
    await page.mouse.wheel(0, -20000);
    await sleep(500);
    check('REAL T1 can be scrolled to on the screen', /\bT1 \d{13}/.test(await rows()), (await rows()).slice(0, 40));
    await page.screenshot({ path: `${OUT}/real-history-first-line.png` });

    // The walkthrough.
    const good = await make('echo "unit tests"; echo "12 passed, 0 failed"');
    await follow(good);
    const frames = `${OUT}/walk`;
    fs.mkdirSync(frames, { recursive: true });
    const times = [];
    cdp.on('Page.screencastFrame', async (f) => {
      fs.writeFileSync(`${frames}/${String(times.length).padStart(5, '0')}.jpg`, Buffer.from(f.data, 'base64'));
      times.push(Math.round(f.metadata.timestamp * 1000));
      await cdp.send('Page.screencastFrameAck', { sessionId: f.sessionId }).catch(() => {});
    });
    await tab('Office');
    await cdp.send('Page.startScreencast', { format: 'jpeg', quality: 80, maxWidth: 1440, maxHeight: 900 });
    await sleep(1500);
    const build = await make(`printf 'int main(void){ return nilai; }\\n' > salah.c; for i in 1 2 3 4 5; do echo "compile step $i of 5"; sleep 1; done; gcc -fdiagnostics-color=always salah.c -o salah`);
    // 1 and 2: from the Office inspector into the terminal.
    await sleep(1500);
    await page.getByRole('button', { name: 'Buka Terminal' }).first().click();
    await page.locator('[data-terminal-workspace]').waitFor();
    check('STEP 1-2 a session opens from Office into the terminal', true);
    await row(build).click({ timeout: 30000 });
    // 3: output while it runs.
    let mid = false;
    await follow(build, 1, async (s) => {
      if (!mid && !s.attempts?.[0]?.terminal && /compile step 2/.test(await rows().catch(() => ''))) {
        mid = true;
        await page.screenshot({ path: `${OUT}/real-running.png` });
      }
    });
    await complete();
    check('STEP 3 the output arrives while the command runs', mid);
    await sleep(1200);
    // 5: the compiler error.
    const result = await page.locator('[data-terminal-result]').innerText();
    check('STEP 5 the compiler error with its exit code', /nilai/.test(await rows()) && /Perintah gagal \(exit 1\)/.test(result), result);
    check('STEP 5 the status tells execution and command apart', /^Eksekusi berakhir · 1 perintah gagal$/.test(await page.locator('[data-terminal-status]').innerText()), await page.locator('[data-terminal-status]').innerText());
    await page.screenshot({ path: `${OUT}/real-compiler-error.png` });
    await sleep(1000);
    // 4 and 6: another session, whose command succeeded.
    await row(good).click();
    await complete();
    await sleep(1500);
    check('STEP 4 and 6 another session shows its successful command', /12 passed/.test(await rows()) && /Semua perintah berhasil/.test(await page.locator('[data-terminal-status]').innerText()), await page.locator('[data-terminal-status]').innerText());
    await page.screenshot({ path: `${OUT}/real-success.png` });
    // 8: the next attempt through Comms.
    await row(build).click();
    await complete();
    await tab('Comms');
    await page.locator(`[data-session-row="${build}"]`).click();
    await sleep(800);
    await page.getByRole('main').getByRole('textbox', { name: 'Instruksi' }).fill(ask(`printf 'int main(void){ return 0; }\\n' > salah.c; for i in 1 2 3 4 5 6 7 8; do echo "rebuild step $i of 8"; sleep 1; done; gcc salah.c -o salah && echo "build ok"`));
    await sleep(800);
    await page.getByRole('main').getByRole('button', { name: 'Kirim' }).click();
    await sleep(1000);
    await page.getByRole('main').getByRole('button', { name: 'Buka Terminal' }).click();
    await page.locator('[data-terminal-workspace]').waitFor();
    // 9: the network goes and comes back while it runs.
    let cut = false;
    await follow(build, 2, async () => {
      if (!cut && /rebuild step 2/.test(await rows().catch(() => ''))) {
        cut = true;
        await context.setOffline(true);
        await page.locator('[data-terminal-status="offline"]').waitFor({ timeout: 8000 });
        await sleep(2000);
        await page.screenshot({ path: `${OUT}/real-offline.png` });
        await context.setOffline(false);
      }
    });
    await complete();
    check('STEP 8 the new attempt started through Comms is followed', (await attemptShown()) === 2);
    const again = await whole();
    check('STEP 9 after disconnect and reconnect every line once', cut && [1, 2, 3, 4, 5, 6, 7, 8].every((i) => again.split(`rebuild step ${i} of 8`).length === 2) && /build ok/.test(again), `cut ${cut}`);
    await sleep(1500);
    // 7: the old attempt.
    await page.getByRole('combobox', { name: 'Pilih attempt' }).selectOption({ index: 0 });
    await page.waitForFunction(() => document.querySelector('[data-terminal]')?.getAttribute('data-terminal-attempt')?.endsWith('-a1'));
    await complete();
    await sleep(1500);
    check('STEP 7 the earlier attempt is read again', /nilai/.test(await rows()));
    // 10: logout.
    await page.getByRole('button', { name: 'Logout', exact: true }).first().click();
    await page.locator('input[type=password]').waitFor({ timeout: 10000 });
    await sleep(1500);
    const left = await page.evaluate(() => document.body.innerText);
    check('STEP 10 logout leaves nothing of the viewer', (await page.locator('[data-terminal]').count()) === 0 && !/nilai|compile step/.test(left) && (await openSockets()) === 0);
    await cdp.send('Page.stopScreencast');
    await sleep(300);
    fs.writeFileSync(`${frames}/times.json`, JSON.stringify(times));
    console.log(`MEASURE film ${times.length} frames`);
    check('no terminal input leaves the page', !writes.some((x) => /terminal/.test(x)));
  } catch (e) {
    check('run', false, String(e).slice(0, 400));
    await page.screenshot({ path: `${OUT}/fail-real.png` }).catch(() => {});
  }
  check('no page error', errors.length === 0, errors.slice(0, 3).join(' | '));
  await browser.close();
  console.log(`\n${count - bad}/${count} passed`);
  process.exit(bad ? 1 : 0);
})();
