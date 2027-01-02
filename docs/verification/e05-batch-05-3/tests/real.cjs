// E05 batch 5.3: the Terminal Viewer over REAL OpenCode 2.5.1 (free route): run.sh real real.cjs.
// First run: the command prints the time of the machine on every line, so the delay to the screen is
// measured by one clock. Second run: a build that ends in a compiler error, filmed for the recording.
const { chromium } = require('playwright-core');
const fs = require('fs');
const OUT = process.env.SHOTS, BASE = 'http://127.0.0.1:3919';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d === '' ? '' : ' - ' + d}`); };
const pct = (values, p) => { const v = [...values].sort((a, b) => a - b); return v.length ? v[Math.min(v.length - 1, Math.floor(v.length * p))] : null; };

const INIT = () => {
  const Real = window.WebSocket;
  window.__got = {};
  window.__shown = {};
  window.__ws = [];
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
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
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
    const made = await api('POST', '/sessions', { workspace_id: w, prompt: ask(command), client_request_id: `e053-real-${Date.now()}-${++n}` });
    if (!made?.id) throw new Error('create: ' + JSON.stringify(made));
    return made.id;
  };
  /** Waits for the end, answering the runtime when it asks to run the command. */
  const follow = async (sid, during = async () => {}) => {
    const answered = new Set();
    for (const t0 = Date.now(); Date.now() - t0 < 180000;) {
      const s = await api('GET', `/sessions/${sid}`);
      for (const p of s.pending_permissions ?? []) {
        if (answered.has(p.id)) continue;
        answered.add(p.id);
        await api('POST', `/sessions/${sid}/permissions/${p.id}/reply`, { decision: 'once', attempt_id: p.attempt_id });
      }
      await during(s);
      if (s.attempts?.[0]?.terminal) return s;
      await sleep(200);
    }
    throw new Error('the attempt did not end');
  };
  const open = async (sid) => {
    await page.getByRole('tab', { name: /Terminal/ }).click();
    await page.locator(`[data-terminal-row="${sid}"]`).click({ timeout: 30000 });
  };
  const rows = () => page.locator('[data-terminal-screen] .xterm-rows').innerText();
  const cdp = await context.newCDPSession(page);
  const metrics = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
  await cdp.send('Performance.enable');

  try {
    // 1. Delay and cost, not filmed.
    const sid = await make('for i in $(seq 1 30); do echo "T$i $(date +%s%3N)"; sleep 0.4; done');
    await open(sid);
    const m0 = await metrics(), t0 = Date.now();
    let early = null;
    const ended = await follow(sid, async (s) => {
      if (!early && !s.attempts?.[0]?.terminal && /T1 \d{13}/.test(await rows().catch(() => ''))) early = { phase: s.attempts[0].phase, lines: (await rows()).match(/T\d+ /g).length };
    });
    await page.locator('[data-terminal-status="complete"]').waitFor({ timeout: 30000 });
    const m1 = await metrics(), wall = (Date.now() - t0) / 1000;
    const shown = await page.evaluate(() => window.__shown);
    const got = await page.evaluate(() => window.__got);
    const e2e = Object.entries(shown).map(([k, [at, printed]]) => at - printed);
    const render = Object.entries(shown).filter(([k]) => got[k]).map(([k, [at]]) => at - got[k]);
    if (!e2e.length) {
      console.log('BLOCKED ' + JSON.stringify({ status: ended.status, failure: ended.lifecycle?.failure ?? ended.provider }));
      throw new Error('the runtime ran no command');
    }
    check('REAL the first line is in the browser before the command ends', Boolean(early) && early.lines < 30, JSON.stringify(early));
    check('REAL all 30 lines reached the screen', e2e.length === 30, `${e2e.length}`);
    check('REAL end-to-end p95 below 1 s', pct(e2e, 0.95) < 1000, `${pct(e2e, 0.95)} ms`);
    console.log('MEASURE real', JSON.stringify({
      model: ended.model,
      printed_to_screen_ms: { p50: pct(e2e, 0.5), p95: pct(e2e, 0.95), max: pct(e2e, 1), n: e2e.length },
      message_to_screen_ms: { p50: pct(render, 0.5), p95: pct(render, 0.95), max: pct(render, 1), n: render.length },
      main_thread_busy_percent: Number((((m1.TaskDuration - m0.TaskDuration) / wall) * 100).toFixed(1)),
      heap_mb: [Number((m0.JSHeapUsedSize / 1e6).toFixed(1)), Number((m1.JSHeapUsedSize / 1e6).toFixed(1))],
      seconds: Number(wall.toFixed(1)),
      terminal_sockets_open_after: await page.evaluate(() => window.__ws.filter((s) => s.url.includes('/ws/terminal') && s.readyState < 2).length),
    }));
    await page.screenshot({ path: `${OUT}/13-opencode-real.png` });

    // 2. The walkthrough, filmed as the browser paints it.
    const frames = `${OUT}/walk`;
    fs.mkdirSync(frames, { recursive: true });
    const times = [];
    cdp.on('Page.screencastFrame', async (f) => {
      fs.writeFileSync(`${frames}/${String(times.length).padStart(5, '0')}.jpg`, Buffer.from(f.data, 'base64'));
      times.push(Math.round(f.metadata.timestamp * 1000));
      await cdp.send('Page.screencastFrameAck', { sessionId: f.sessionId }).catch(() => {});
    });
    await page.getByRole('tab', { name: /Office/ }).click();
    await cdp.send('Page.startScreencast', { format: 'jpeg', quality: 80, maxWidth: 1440, maxHeight: 900 });
    await sleep(1500);
    const build = await make(`printf 'int main(void){ return nilai; }\\n' > salah.c; for i in 1 2 3 4 5; do echo "compile step $i of 5"; sleep 1; done; gcc -fdiagnostics-color=always salah.c -o salah`);
    await open(build);
    let mid = false;
    const built = await follow(build, async (s) => {
      if (!mid && !s.attempts?.[0]?.terminal && /compile step 2/.test(await rows().catch(() => ''))) {
        mid = true;
        await page.screenshot({ path: `${OUT}/real-running.png` });
      }
    });
    await page.locator('[data-terminal-status="complete"]').waitFor({ timeout: 30000 });
    await sleep(1500);
    check('REAL the build is seen while it runs', mid);
    check('REAL the compiler error is shown with its exit code', /nilai/.test(await rows()) && /gagal \(exit 1\)/.test(await page.locator('[data-terminal-result]').innerText()), await page.locator('[data-terminal-result]').innerText());
    check('REAL the colours of the compiler are drawn', (await page.locator('[data-terminal-screen] .xterm-rows [class*="xterm-fg-"]').count()) > 0);
    await page.screenshot({ path: `${OUT}/real-compiler-error.png` });
    await page.getByRole('button', { name: 'Cari teks' }).click();
    await page.getByRole('textbox', { name: 'Teks yang dicari' }).pressSequentially('nilai', { delay: 120 });
    await sleep(900);
    await page.getByRole('button', { name: 'Hasil berikutnya' }).click();
    await sleep(900);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Perbesar huruf' }).click();
    await page.getByRole('button', { name: 'Perbesar huruf' }).click();
    await sleep(900);
    await page.getByRole('button', { name: 'Perbesar terminal' }).click();
    await sleep(1500);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: /kembalikan ukuran huruf standar/ }).click();
    await page.locator(`[data-terminal-row="${sid}"]`).click();
    await sleep(2000);
    await page.getByRole('tab', { name: /Comms/ }).click();
    await sleep(1200);
    await page.getByRole('main').getByRole('button', { name: 'Buka Terminal' }).click();
    await sleep(2000);
    await cdp.send('Page.stopScreencast');
    await sleep(300);
    fs.writeFileSync(`${frames}/times.json`, JSON.stringify(times));
    console.log(`MEASURE film ${times.length} frames`);
  } catch (e) {
    check('run', false, String(e).slice(0, 400));
    await page.screenshot({ path: `${OUT}/fail-real.png` }).catch(() => {});
  }
  check('no page error', errors.length === 0, errors.slice(0, 3).join(' | '));
  await browser.close();
  console.log(`\n${count - bad}/${count} passed`);
  process.exit(bad ? 1 : 0);
})();
