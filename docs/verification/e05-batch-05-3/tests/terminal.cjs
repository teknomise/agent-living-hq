// E05 batch 5.3: the Terminal Viewer in real Chrome against the built UI, Control Plane, Executor and
// SurrealDB with the deterministic runtime of the backend tests (run.sh fake terminal.cjs). Gaps,
// truncation and hostile sequences that the server would not let through are made by answering the
// terminal requests in the browser. All output is synthetic.
const { chromium } = require('playwright-core');
const { execFileSync, spawnSync } = require('child_process');
const C = process.env.AHQ_C, OUT = process.env.SHOTS;
const BASE = 'http://127.0.0.1:3919';
const OWNER = ['owner', 'r4-synthetic-owner-pass'], EVE = ['eve', 'eve-synthetic-pass'];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sh = (cmd) => execFileSync('docker', ['exec', C, 'sh', '-c', cmd], { encoding: 'utf8' }).trim();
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
const spawns = () => Number(sh('cat /work/state/spawn-count.txt 2>/dev/null || echo 0'));

// Every socket the page made, with what it sent and when output reached it.
const INIT = () => {
  const Real = window.WebSocket;
  window.__ws = [];
  window.__sent = [];
  window.WebSocket = class extends Real {
    constructor(url, protocols) { super(url, protocols); window.__ws.push(this); }
    send(data) { window.__sent.push([this.url, String(data)]); return super.send(data); }
  };
};
const terminalSockets = (page) => page.evaluate(() => window.__ws.filter((s) => s.url.includes('/ws/terminal') && s.readyState < 2).length);

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const errors = [], logged = [], writes = [];
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: BASE });
  await context.addInitScript(INIT);
  const watch = (page) => {
    page.on('pageerror', (e) => errors.push(String(e)));
    page.on('console', (m) => logged.push(m.text()));
    page.on('request', (r) => { if (r.method() !== 'GET') writes.push(`${r.method()} ${new URL(r.url()).pathname}`); });
    return page;
  };
  const page = watch(await context.newPage());
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    let parsed = null;
    try { parsed = await r.json(); } catch { /* none */ }
    return { status: r.status, body: parsed };
  }, [m, p, body]);
  const ready = (p = page) => p.waitForSelector('select[aria-label=Workspace]', { timeout: 30000 });
  const signIn = async (who, p = page) => {
    await p.fill('input[autocomplete=username]', who[0]);
    await p.fill('input[type=password]', who[1]);
    await p.click('button[type=submit]');
    await ready(p);
  };
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const over = (sid, k = 1) => until(`attempt ${k} of ${sid} over`, async () => { const s = await get(sid); return s.attempts?.length >= k && s.attempts[k - 1].terminal ? s : null; }, 90000, 250);
  const tab = async (name, p = page) => { await p.getByRole('tab', { name: new RegExp(name) }).first().click(); await sleep(300); };
  const pane = (p = page) => p.locator('[data-terminal]');
  const status = (p = page) => p.locator('[data-terminal-status]').getAttribute('data-terminal-status');
  const inStatus = (code, ms = 40000, p = page) => p.locator(`[data-terminal-status="${code}"]`).waitFor({ timeout: ms });
  const rows = (p = page) => p.locator('[data-terminal-screen] .xterm-rows').innerText();
  const rowCount = (p = page) => p.locator('[data-terminal-screen] .xterm-rows > div').count();
  const row = (sid, p = page) => p.locator(`[data-terminal-row="${sid}"]`);
  const select = async (sid, p = page) => { await row(sid, p).click(); await p.locator(`[data-terminal-row="${sid}"][aria-current=true]`).waitFor(); await sleep(500); };
  const tool = (name, p = page) => p.getByRole('toolbar', { name: 'Alat terminal' }).getByRole('button', { name, exact: true });
  /** The whole scrollback, through the plain text view. */
  const full = async (p = page) => {
    await tool('Tampilan teks biasa', p).click();
    const text = await p.locator('[data-terminal-plain]').textContent();
    await tool('Tampilan teks biasa', p).click();
    return text;
  };
  const times = (text, part) => text.split(part).length - 1;
  const shot = async (name, p = page) => { await sleep(500); await p.screenshot({ path: `${OUT}/${name}.png` }); };
  const toTerminal = async (sid) => { await tab('Terminal'); await select(sid); };
  let w, n = 0;
  const id = () => `e053-term-${String(++n).padStart(4, '0')}`;
  const make = async (prompt, finish = true) => {
    const made = await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: id() });
    if (!made.body?.id) throw new Error('create: ' + JSON.stringify(made.body));
    if (finish) await over(made.body.id);
    return made.body.id;
  };
  const scenario = async (name, fn) => {
    if (process.env.ONLY && !process.env.ONLY.split(',').some((o) => name.startsWith(o))) return;
    console.log(`--- ${name}`);
    try { await fn(); } catch (e) {
      check(`${name}: finished`, false, String(e).split('\n').slice(0, 8).join(' | '));
      await shot(`fail-${name.split(' ')[0]}`).catch(() => {});
      await page.unrouteAll({ behavior: 'ignoreErrors' }).catch(() => {});
      await context.setOffline(false);
      await page.setViewportSize({ width: 1440, height: 900 });
      await page.goto(BASE + '/').catch(() => {});
      await ready().catch(() => {});
    }
  };
  const s = {};

  try {
    await page.goto(BASE + '/');
    await signIn(OWNER);
    w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;

    await scenario('T00 the view before any session', async () => {
      await tab('Terminal');
      await page.locator('[data-terminal-none]').waitFor();
      check('T00 an empty terminal says why', /Belum ada sesi/.test(await page.locator('[data-terminal-none]').innerText()));
      const names = await page.getByRole('tablist', { name: 'Primary workspace modes' }).getByRole('tab').evaluateAll((t) => t.map((x) => x.getAttribute('title')));
      check('T00 navigation order is Office, Communication, Multi-Agent, Terminal', names.join(',') === 'Office,Communication,Multi-Agent,Terminal', names.join(','));
      await tab('Office');
    });

    await scenario('T05 T07 T24 short, failing and shell-less runs', async () => {
      s.fast = await make('SH:fast');
      s.fail = await make('SH:exit3');
      s.none = await make('USE:read DONE');
    });

    await scenario('T01 from the Office inspector', async () => {
      await page.reload(); await ready();
      await tab('Office');
      const sockets = spawns();
      await page.getByRole('button', { name: 'Buka Terminal' }).first().click();
      await page.locator('[data-terminal-workspace]').waitFor();
      const current = await page.locator('[data-terminal-row][aria-current=true]').getAttribute('data-terminal-row');
      check('T01 the inspector opens the terminal of its session', current === s.fast || current === s.fail || current === s.none, current);
      await select(s.fast);
      await inStatus('complete');
      check('T05 the output of a short command is shown', (await full()).includes('FAST-ONE'));
      check('T05 the command and its result stand beside the output', /synthetic fast/.test(await page.locator('[data-terminal-command]').innerText()) && /exit 0/.test(await page.locator('[data-terminal-result]').innerText()));
      check('T01 opening the terminal started nothing', spawns() === sockets);
      check('T05 a read-only mark is shown', /HANYA BACA/i.test(await page.locator('[data-read-only]').textContent()));
    });

    await scenario('T02 from Communication', async () => {
      await tab('Comms');
      await page.locator(`[data-session-row="${s.fail}"]`).click();
      await sleep(500);
      await page.getByRole('main').getByRole('button', { name: 'Buka Terminal' }).click();
      await page.locator(`[data-terminal-row="${s.fail}"][aria-current=true]`).waitFor();
      await inStatus('complete');
      check('T02 Comms opens the terminal of the open session', true);
      check('T07 the error output and its exit code are shown', (await full()).includes('boom') && /gagal \(exit 3\)/.test(await page.locator('[data-terminal-result]').innerText()));
      await shot('05-test-failed');
    });

    await scenario('T03 from a Multi-Agent panel', async () => {
      await tab('Multi');
      if (!(await page.locator(`[data-panel-session="${s.fast}"]`).count())) {
        await page.getByRole('button', { name: /Pilih sesi/ }).first().click();
        await page.locator(`[data-pick="${s.fast}"]`).click();
      }
      await page.locator(`[data-panel-session="${s.fast}"]`).getByRole('button', { name: 'Pilihan panel' }).click();
      await page.getByRole('button', { name: 'Buka Terminal' }).click();
      await page.locator(`[data-terminal-row="${s.fast}"][aria-current=true]`).waitFor();
      check('T03 the panel menu opens the terminal of that panel', true);
    });

    await scenario('T24 a run without shell activity', async () => {
      await toTerminal(s.none);
      await inStatus('complete');
      const text = await page.locator('[data-terminal-empty]').innerText();
      check('T24 it says that no shell command ran, and what was used', /tidak menjalankan perintah shell/.test(text) && /read/.test(text), text);
      await shot('01-terminal-empty');
    });

    await scenario('T04 output arrives while the command runs', async () => {
      s.steps = await make('SH:steps', false);
      await row(s.steps).waitFor();
      await select(s.steps);
      await until('first line', async () => (await rows()).includes('STEP-1'), 30000, 50);
      const during = await get(s.steps);
      check('T04 the first line is on screen before the command ends', !during.attempts[0].terminal && !(await rows()).includes('STEP-5'), during.attempts[0].phase);
      check('T04 the status says output is arriving', (await status()) === 'receiving', await status());
      check('T04 the command is marked as running', /berjalan/.test(await page.locator('[data-terminal-result]').innerText()));
      check('T04 the session list marks the shell as busy', (await row(s.steps).locator('[data-shell-busy]').count()) === 1);
      await shot('02-shell-running');
      await over(s.steps);
      await inStatus('complete');
      const text = await full();
      check('T04 every line once', [1, 2, 3, 4, 5].every((i) => times(text, `STEP-${i}`) === 1), text.replace(/\n/g, ' '));
      await shot('04-test-succeeded');
    });

    await scenario('T08 T09 T21 colours, multibyte text and hostile sequences from the runtime', async () => {
      const title = await page.title();
      await page.evaluate(() => navigator.clipboard.writeText('BEFORE'));
      s.uni = await make('SH:uni');
      await row(s.uni).waitFor(); await select(s.uni); await inStatus('complete');
      const text = await full();
      check('T09 characters split over two reads are whole', text.includes('Aé漢¢ 😀') || (text.includes('Aé') && text.includes('😀') && !text.includes('\uFFFD')), JSON.stringify(text));
      s.evil = await make('SH:evil');
      await row(s.evil).waitFor(); await select(s.evil); await inStatus('complete');
      check('T08 an allowed colour is drawn', (await page.locator('[data-terminal-screen] .xterm-rows .xterm-fg-1', { hasText: 'red' }).count()) > 0);
      check('T21 nothing changed the title or the clipboard', (await page.title()) === title && (await page.evaluate(() => navigator.clipboard.readText())) === 'BEFORE');
      check('T21 no link was made', (await page.locator('[data-terminal-screen] a').count()) === 0 && context.pages().length === 1);
    });

    await scenario('T06 T10 T11 T12 long output, search, copy, size and reading back', async () => {
      s.big = await make('SH:big');
      await row(s.big).waitFor();
      const t0 = Date.now();
      await select(s.big);
      await until('end of the long output', async () => (await rows()).includes('END'), 30000);
      check('T06 long output is shown to its end', true, `${Date.now() - t0} ms`);
      check('T16 what the server no longer keeps is said', (await page.locator('[data-terminal-missing]').count()) === 1, await page.locator('[data-terminal-missing]').innerText().catch(() => 'nothing'));
      await shot('03-long-build');
      await page.evaluate(() => {
        window.__worst = 0;
        window.__watch = new PerformanceObserver((l) => l.getEntries().forEach((e) => (window.__worst = Math.max(window.__worst, e.duration))));
        window.__watch.observe({ entryTypes: ['longtask'] });
      });
      const area = await page.locator('[data-terminal-screen]').boundingBox();
      await page.mouse.move(area.x + area.width / 2, area.y + area.height / 2);
      for (let i = 0; i < 40; i++) await page.mouse.wheel(0, -120);
      await sleep(500);
      const long = await page.evaluate(() => { window.__watch.disconnect(); return window.__worst; });
      check('T06 scrolling back does not freeze the page', long < 200, `longest task ${Math.round(long)} ms`);
      check('T12 reading back shows the way down', (await page.locator('[data-terminal-latest]').count()) === 1 && !(await rows()).includes('END'));
      await page.locator('[data-terminal-latest]').click();
      await until('bottom', async () => (await rows()).includes('END'), 5000);
      check('T12 the button returns to the latest output', true);

      await toTerminal(s.uni); await inStatus('complete');
      await toTerminal(s.steps); await inStatus('complete');
      await tool('Cari teks').click();
      await page.getByRole('textbox', { name: 'Teks yang dicari' }).fill('STEP-');
      await until('count', async () => /\/5$/.test(await page.locator('[data-find-count]').innerText()), 5000);
      // The search bar takes rows away, and the addon looks again shortly after a new size.
      await sleep(700);
      const first = await page.locator('[data-find-count]').innerText();
      await page.getByRole('button', { name: 'Hasil berikutnya' }).click();
      await sleep(300);
      const second = await page.locator('[data-find-count]').innerText();
      await page.getByRole('button', { name: 'Hasil sebelumnya' }).click();
      await sleep(300);
      check('T10 search counts the results and moves both ways', first !== second && (await page.locator('[data-find-count]').innerText()) === first, `${first} → ${second}`);
      await shot('06-search');
      await tool('Salin teks terpilih').click();
      await until('copied', async () => (await page.evaluate(() => navigator.clipboard.readText())) === 'STEP-', 5000);
      check('T10 the selected text is copied with the button', true);
      await page.getByRole('textbox', { name: 'Teks yang dicari' }).press('Escape');
      check('T10 Escape closes the search', (await page.getByRole('search').count()) === 0);
      await page.evaluate(() => navigator.clipboard.writeText('BEFORE'));
      const line = page.locator('[data-terminal-screen] .xterm-rows > div', { hasText: 'STEP-3' }).first();
      const at = await line.boundingBox();
      await page.mouse.click(at.x + 20, at.y + at.height / 2, { clickCount: 3 });
      await page.keyboard.press('Control+c');
      const copied = await until('copied by keys', async () => { const t = await page.evaluate(() => navigator.clipboard.readText()); return t !== 'BEFORE' ? t : null; }, 5000).catch(() => 'BEFORE');
      check('T10 text selected with the mouse is copied with Ctrl+C', copied.includes('STEP-3'), JSON.stringify(copied));

      const before = await rowCount();
      const sent = writes.length;
      for (let i = 0; i < 4; i++) await tool('Perbesar huruf').click();
      await sleep(600);
      check('T11 the font grows', (await page.getByRole('button', { name: /^17px, kembalikan/ }).count()) === 1);
      const grown = await rowCount();
      check('T11 the rows follow the font', grown < before, `${before} → ${grown}`);
      await page.getByRole('button', { name: /kembalikan ukuran huruf standar/ }).click();
      await page.setViewportSize({ width: 1440, height: 600 });
      await sleep(700);
      const small = await rowCount();
      check('T11 the rows follow the window', small < before, `${before} → ${small}`);
      await page.setViewportSize({ width: 1440, height: 900 });
      check('T11 resizing sends nothing to the server', writes.length === sent && (await page.evaluate(() => window.__sent.filter((x) => x[0].includes('/ws/terminal')).length)) === 0, writes.slice(sent).join(','));
      await tool('Perbesar terminal').click();
      check('T11 the enlarged terminal takes the workspace', (await page.locator('[data-terminal-sessions]').count()) === 0);
      await shot('08-maximised');
      await page.keyboard.press('Escape');
      await page.locator('[data-terminal-sessions]').waitFor();
      check('T11 Escape brings the list back', true);
    });

    await scenario('T12 reading while output keeps arriving', async () => {
      await page.setViewportSize({ width: 1440, height: 420 });
      s.drip = await make('SH:drip', false);
      await row(s.drip).waitFor(); await select(s.drip);
      await until('some lines', async () => (await rows()).includes('LINE-14'), 30000);
      await pane().getByLabel('Keluaran terminal, hanya baca').focus();
      await page.keyboard.press('Home');
      await sleep(400);
      const top = await rows();
      await sleep(1500);
      check('T12 new output does not move a reader away', (await rows()) === top && top.includes('LINE-00'));
      check('T12 new output is announced', /Keluaran baru/.test(await page.locator('[data-terminal-latest]').innerText()));
      await over(s.drip);
      await toTerminal(s.fast); await inStatus('complete');
      await toTerminal(s.drip); await inStatus('complete');
      await sleep(500);
      check('T13 the reading place of a session is kept apart', (await rows()).includes('LINE-00') && !(await rows()).includes('LINE-29'));
      await page.setViewportSize({ width: 1440, height: 900 });
    });

    await scenario('T13 T14 sessions and attempts', async () => {
      await toTerminal(s.fast); await inStatus('complete');
      const a = await full();
      await toTerminal(s.fail); await inStatus('complete');
      const b = await full();
      check('T13 each session shows only its own output', a.includes('FAST-ONE') && !a.includes('boom') && b.includes('boom') && !b.includes('FAST-ONE'));
      const head = await get(s.fail);
      const made = await api('POST', `/sessions/${s.fail}/messages`, { prompt: 'SH:steps', client_request_id: id(), attempt_id: head.attempts[0].attempt_id });
      if (made.status >= 300) throw new Error('message: ' + JSON.stringify(made.body));
      await until('second attempt shown', async () => (await rows()).includes('STEP-1'), 30000);
      check('T14 a new attempt is followed without being asked', !(await full()).includes('boom'));
      await over(s.fail, 2);
      const picker = page.getByRole('combobox', { name: 'Pilih attempt' });
      check('T14 both attempts are offered', (await picker.locator('option').count()) === 2);
      await shot('07-attempt-picker');
      await tool('Attempt sebelumnya').click();
      await until('first attempt', async () => (await full()).includes('boom'), 15000);
      check('T14 the previous attempt shows its own output only', !(await full()).includes('STEP-1'));
      check('T14 there is nothing before the first attempt', await tool('Attempt sebelumnya').isDisabled());
      await picker.selectOption({ index: 1 });
      await until('latest again', async () => (await full()).includes('STEP-5'), 15000);
      check('T14 the latest attempt again', true);
    });

    await scenario('T15 reload and reconnect without a duplicate', async () => {
      await toTerminal(s.steps); await inStatus('complete');
      await page.reload(); await ready();
      await page.locator(`[data-terminal-row="${s.steps}"][aria-current=true]`).waitFor();
      await inStatus('complete');
      const text = await full();
      check('T15 after a reload the same view, every line once', [1, 2, 3, 4, 5].every((i) => times(text, `STEP-${i}`) === 1));
      s.cut = await make('SH:drip', false);
      await row(s.cut).waitFor(); await select(s.cut);
      await until('first lines', async () => (await rows()).includes('LINE-03'), 30000);
      await context.setOffline(true);
      await inStatus('offline', 5000);
      await shot('09-disconnected');
      check('T15 a lost network is said, and what was read stays', (await rows()).includes('LINE-03'));
      await sleep(1500);
      await context.setOffline(false);
      await over(s.cut);
      await inStatus('complete');
      const after = await full();
      const lines = [...Array(30).keys()].map((i) => `LINE-${String(i).padStart(2, '0')}`);
      check('T15 after the network returns every line once', lines.every((l) => times(after, l) === 1), lines.filter((l) => times(after, l) !== 1).join(','));
      check('T15 no stream is left behind when the output is complete', (await terminalSockets(page)) === 0);
    });

    await scenario('T16 T21 gaps, truncation and hostile output answered in the browser', async () => {
      await toTerminal(s.fast); await inStatus('complete');
      const title = await page.title();
      await page.evaluate(() => navigator.clipboard.writeText('BEFORE'));
      const hostile = '\u001b]52;c;U1lOVEg=\u0007\u001b]0;owned\u0007\u001b]8;;http://evil.example\u001b\\LINK\u001b]8;;\u001b\\ http://evil.example \u001b[8;99;99t\u001b[6n\u001b[c<img src=x onerror=window.__hit=1>\n';
      await page.route('**/terminal?after=*', async (route) => {
        const real = await (await route.fetch()).json();
        const after = Number(new URL(route.request().url()).searchParams.get('after'));
        const records = after >= 13 ? [] : [
          { seq: 11, at_ms: 1, kind: 'shell_start', shell_id: 'z', call_id: 'z', command: '<b>not markup</b>' },
          { seq: 12, at_ms: 2, kind: 'output', shell_id: 'z', call_id: 'z', text: hostile },
          { seq: 13, at_ms: 3, kind: 'gap', shell_id: 'z', reason: 'output_too_large' },
        ];
        await route.fulfill({ json: { ...real, state: 'incomplete', records, first_seq: 11, last_seq: 13, next_after: 13, has_more: false, truncated: true } });
      });
      await toTerminal(s.fail); await toTerminal(s.fast);
      await inStatus('incomplete', 15000);
      check('T16 truncated history is said', (await page.locator('[data-terminal-truncated]').count()) === 1);
      check('T16 a gap is said with its reason', (await page.locator('[data-terminal-gap="output_too_large"]').count()) === 1);
      check('T16 it is not called complete', !/Eksekusi (selesai|berakhir)|perintah berhasil/.test(await page.locator('[data-terminal]').innerText()));
      await shot('10-incomplete');
      check('T21 a command is text, never markup', (await page.locator('[data-terminal-command]').textContent()) === '<b>not markup</b>');
      check('T21 output is text, never markup', (await page.evaluate(() => window.__hit)) === undefined && (await rows()).includes('<img'));
      check('T21 clipboard, title and window stay as they were', (await page.title()) === title && (await page.evaluate(() => navigator.clipboard.readText())) === 'BEFORE' && context.pages().length === 1);
      check('T21 no link is made of an address', (await page.locator('[data-terminal-screen] a').count()) === 0);
      check('T21 a query in the output is not answered to the server', (await page.evaluate(() => window.__sent.filter((x) => x[0].includes('/ws/terminal')).length)) === 0);
      await page.unroute('**/terminal?after=*');
      // The answered view is left, so that the next scenario reads the server again.
      await toTerminal(s.fail);
    });

    await scenario('T19 T20 keyboard and paste send nothing', async () => {
      await toTerminal(s.fast); await inStatus('complete');
      const before = { spawns: spawns(), writes: writes.length, text: await full(), sessions: (await api('GET', '/sessions')).body.sessions.length };
      const input = pane().getByLabel('Keluaran terminal, hanya baca');
      await input.focus();
      await page.keyboard.type('echo INJECTED');
      await page.keyboard.press('Enter');
      await page.keyboard.press('Control+c');
      await page.evaluate(() => navigator.clipboard.writeText('rm -rf INJECTED\n'));
      await page.keyboard.press('Control+v');
      await page.evaluate(() => {
        const data = new DataTransfer();
        data.setData('text/plain', 'INJECTED\n');
        document.querySelector('[data-terminal-screen] textarea').dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
      });
      await sleep(1000);
      check('T20 typing and pasting change nothing on screen', (await full()) === before.text);
      check('T20 no request and no socket message leaves the page', writes.length === before.writes && (await page.evaluate(() => window.__sent.filter((x) => x[0].includes('/ws/terminal')).length)) === 0, writes.slice(before.writes).join(','));
      check('T23 no session and no process is added', spawns() === before.spawns && (await api('GET', '/sessions')).body.sessions.length === before.sessions);
      await input.focus();
      await page.keyboard.press('Tab');
      check('T20 Tab leaves the terminal', await page.evaluate(() => document.activeElement?.tagName !== 'TEXTAREA'));
      await input.focus();
      await page.keyboard.press('Control+f');
      check('Ctrl+F opens the search of the terminal', (await page.getByRole('search').count()) === 1);
      await page.keyboard.press('Escape');
      const labels = await page.getByRole('toolbar', { name: 'Alat terminal' }).getByRole('button').evaluateAll((b) => b.map((x) => [x.getAttribute('aria-label'), x.getAttribute('title')]));
      check('every tool has a name and a tooltip', labels.every(([a, t]) => a && t), JSON.stringify(labels.filter(([a, t]) => !a || !t)));
      check('there is no command input and no Run button', (await page.locator('[data-terminal-workspace] button', { hasText: /run|jalankan|execute/i }).count()) === 0 && (await page.locator('[data-terminal-workspace] textarea:not([readonly])').count()) === 0);
    });

    await scenario('T22 T23 opening and closing many times', async () => {
      const cdp = await context.newCDPSession(page);
      const heap = async () => { await cdp.send('HeapProfiler.collectGarbage'); await cdp.send('HeapProfiler.collectGarbage'); return (await cdp.send('Runtime.getHeapUsage')).usedSize; };
      const nodes = () => page.evaluate(() => document.getElementsByTagName('*').length);
      const before = { spawns: spawns(), sessions: (await api('GET', '/sessions')).body.sessions.length };
      await toTerminal(s.big); await until('end', async () => (await rows()).includes('END'));
      const cycle = async () => { await tab('Office'); await tab('Terminal'); await until('shown', async () => (await rows()).includes('END'), 15000, 50); };
      for (let i = 0; i < 5; i++) await cycle();
      const h1 = await heap(), n1 = await nodes();
      let most = 0;
      for (let i = 0; i < 30; i++) { await cycle(); most = Math.max(most, await terminalSockets(page)); }
      const h2 = await heap(), n2 = await nodes();
      console.log('MEASURE heap', JSON.stringify({ after5: h1, after35: h2, nodes: [n1, n2], sockets: most }));
      check('T22 memory does not grow without bound over 30 more openings', h2 < h1 * 1.25 + 3e6, `${(h1 / 1e6).toFixed(1)} → ${(h2 / 1e6).toFixed(1)} MB`);
      check('T22 the page does not collect elements', n2 < n1 * 1.1, `${n1} → ${n2}`);
      await tab('Office');
      check('T22 no stream of a closed viewer stays', (await terminalSockets(page)) === 0);
      check('T23 no session and no process is added', spawns() === before.spawns && (await api('GET', '/sessions')).body.sessions.length === before.sessions);
    });

    await scenario('REQ no request loop on a running and on a finished viewer', async () => {
      const seen = [];
      const note = (r) => { if (r.url().includes('/terminal?')) seen.push(Date.now()); };
      page.on('request', note);
      await toTerminal(s.fast); await inStatus('complete');
      const t0 = seen.length;
      await sleep(21000);
      check('REQ a finished viewer asks only to confirm access', seen.length - t0 <= 3, `${seen.length - t0} requests in 21 s`);
      page.off('request', note);
    });

    await scenario('A11Y and responsive', async () => {
      await toTerminal(s.steps); await inStatus('complete');
      await page.addScriptTag({ path: require.resolve('axe-core') });
      const found = await page.evaluate(async () => (await window.axe.run(document.querySelector('[data-terminal-workspace]'), { runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'] })).violations.map((v) => `${v.id}[${v.impact}] ${v.nodes.slice(0, 3).map((n) => n.target.join(' ')).join(', ')}`));
      check('A11Y the terminal view has no WCAG violation', found.length === 0, found.join(' | '));
      for (const [width, height] of [[1920, 1080], [1440, 900], [1280, 800], [1024, 768], [768, 1024], [390, 844]]) {
        await page.setViewportSize({ width, height });
        await sleep(800);
        const m = await page.evaluate(() => {
          const screen = document.querySelector('[data-terminal-screen]').getBoundingClientRect();
          const nav = document.querySelector('[aria-label="Primary workspace modes"]').getBoundingClientRect();
          const header = document.querySelector('header').getBoundingClientRect();
          return { sideways: document.documentElement.scrollWidth - window.innerWidth, w: screen.width, h: screen.height, navRight: nav.right, headerHeight: header.height };
        });
        check(`RESPONSIVE ${width}x${height}: no sideways scroll, navigation in view, room for output`, m.sideways <= 0 && m.navRight <= width && m.h > height * 0.4 && m.w > width * 0.6, JSON.stringify(m));
        const clipped = await page.getByRole('toolbar', { name: 'Alat terminal' }).evaluate((t) => t.scrollWidth - t.clientWidth);
        check(`RESPONSIVE ${width}x${height}: every tool is in view`, clipped <= 0, `${clipped}px`);
        await page.screenshot({ path: `${OUT}/size-${width}x${height}.png` });
        if (width === 768) await shot('11-tablet');
      }
      await page.setViewportSize({ width: 1440, height: 900 });
    });

    await scenario('MOBILE a phone', async () => {
      const phone = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true });
      await phone.addInitScript(INIT);
      const p = watch(await phone.newPage());
      await p.goto(BASE + '/');
      await signIn(OWNER, p);
      await tab('Terminal', p);
      await p.getByRole('combobox', { name: 'Pilih sesi' }).selectOption(s.drip);
      await p.locator('[data-terminal-status="complete"]').waitFor();
      await sleep(800);
      check('MOBILE a compact session picker, no sidebar', (await p.locator('[data-terminal-sessions]').isVisible().catch(() => false)) === false);
      const input = p.locator('[data-terminal-screen] textarea');
      check('MOBILE no on-screen keyboard is asked for', (await input.getAttribute('inputmode')) === 'none' && (await input.getAttribute('readonly')) !== null);
      const before = await rows(p);
      const box = await p.locator('[data-terminal-screen]').boundingBox();
      const cdp = await phone.newCDPSession(p);
      const x = box.x + box.width / 2;
      const touch = (type, y) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x, y }] });
      await touch('touchStart', box.y + 40);
      for (let y = box.y + 40; y < box.y + box.height - 20; y += 30) await touch('touchMove', y);
      await touch('touchEnd');
      await sleep(600);
      check('MOBILE a finger scrolls the output', (await rows(p)) !== before);
      await shot('12-mobile', p);
      await tool('Tampilan teks biasa', p).click();
      const plain = p.locator('[data-terminal-plain]');
      check('MOBILE the text view holds the whole output, selectable', (await plain.textContent()).includes('LINE-00') && (await plain.evaluate((e) => getComputedStyle(e).userSelect)) !== 'none');
      await plain.evaluate((e) => { const r = document.createRange(); r.selectNodeContents(e); const s = getSelection(); s.removeAllRanges(); s.addRange(r); });
      await sleep(200);
      check('MOBILE selected text can be copied with the button', !(await tool('Salin teks terpilih', p).isDisabled()));
      await phone.close();
    });

    await scenario('T17 T18 T19 rights that end', async () => {
      // A second account: the server only makes one when there is none.
      const owner = sql('SELECT principal, password_hash, created_ms FROM user_account;')[0][0];
      sh(`sed 's/OWNER_PASSWORD=r4-synthetic-owner-pass/OWNER_PASSWORD=${EVE[1]}/; s/OWNER_PRINCIPAL=owner/OWNER_PRINCIPAL=eve/' /work/cp.sh > /work/cp-eve.sh`);
      const restart = async (script) => {
        sh('pkill -f "^/bin2/agent-hq-server" || true'); await sleep(700);
        execFileSync('docker', ['exec', '-d', C, 'bash', script]);
        await until('server back', async () => (await fetch(BASE + '/api/healthz')).ok, 20000, 200);
        await sleep(1500);
      };
      sql('DELETE user_account;');
      await restart('/work/cp-eve.sh');
      sql(`CREATE user_account SET principal='owner', password_hash='${owner.password_hash}', created_ms=${owner.created_ms};`);
      await restart('/work/cp.sh');
      await page.goto(BASE + '/'); await sleep(1000);
      if (await page.locator('input[autocomplete=username]').count()) await signIn(OWNER);
      await ready();
      await toTerminal(s.fast); await inStatus('complete');
      const aid = (await get(s.fast)).attempts[0].attempt_id;
      check('T18 the owner reads the output', (await full()).includes('FAST-ONE'));

      const other = await browser.newContext();
      await other.addInitScript(INIT);
      const p = watch(await other.newPage());
      await p.goto(BASE + '/');
      await signIn(EVE, p);
      const read = await p.evaluate(async ([sid, aid]) => { const r = await fetch(`/api/sessions/${sid}/attempts/${aid}/terminal`); return { status: r.status, text: await r.text() }; }, [s.fast, aid]);
      check('T19 another account cannot read the terminal', read.status === 403 && !read.text.includes('FAST-ONE'), String(read.status));
      const ws = await p.evaluate(([sid, aid]) => new Promise((done) => {
        const got = [];
        const sock = new WebSocket(`ws://${location.host}/api/ws/terminal?session_id=${sid}&attempt_id=${aid}&after=0&principal=eve`);
        sock.onmessage = (e) => got.push(String(e.data));
        sock.onclose = () => done(got);
        setTimeout(() => done(got), 5000);
      }), [s.fast, aid]);
      check('T19 another account gets no stream', ws.length === 0);
      await tab('Terminal', p);
      check('T19 the session of another account is not offered', (await p.locator('[data-terminal-row]').count()) === 0);
      await other.close();

      s.away = await make('SH:drip', false);
      await row(s.away).waitFor(); await select(s.away);
      await until('first lines', async () => (await rows()).includes('LINE-02'), 30000);
      sql(`UPDATE workspace SET owner_principal='nobody' WHERE name='e07-ws';`);
      const t0 = Date.now();
      await until('output gone', async () => !(await page.locator('body').textContent()).includes('LINE-0'), 20000, 100);
      const took = Date.now() - t0;
      check('T18 a workspace taken away removes a running terminal from the screen', took < 12000, `${took} ms`);
      await sleep(3000);
      check('T18 no stream and no reconnect stays', (await terminalSockets(page)) === 0);
      sql(`UPDATE workspace SET owner_principal='owner' WHERE name='e07-ws';`);
      await page.reload(); await ready();
      await toTerminal(s.fast); await inStatus('complete');
      sql(`UPDATE workspace SET owner_principal='nobody' WHERE name='e07-ws';`);
      const t1 = Date.now();
      await until('finished output gone', async () => !(await page.locator('body').textContent()).includes('FAST-ONE'), 25000, 200);
      check('T18 finished output goes too', true, `${Date.now() - t1} ms`);
      sql(`UPDATE workspace SET owner_principal='owner' WHERE name='e07-ws';`);
      await page.reload(); await ready();
      await toTerminal(s.fast); await inStatus('complete');

      const keys = await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]));
      check('T17 no terminal content is kept in the browser storage', !keys.includes('FAST-ONE') && !keys.includes('synthetic fast'), keys.slice(0, 300));
      check('T17 no database is made in the browser', (await page.evaluate(async () => (await indexedDB.databases()).length)) === 0);
      await page.getByRole('button', { name: 'Logout', exact: true }).first().click();
      await page.locator('input[autocomplete=username]').waitFor();
      await sleep(1000);
      check('T17 after logout nothing of the terminal is on the page', !(await page.locator('body').textContent()).includes('FAST-ONE') && (await pane().count()) === 0);
      check('T17 after logout no terminal stream is open', (await terminalSockets(page)) === 0);
      await signIn(EVE);
      await tab('Terminal');
      check('T17 the next account sees nothing of the last', (await page.locator('[data-terminal-row]').count()) === 0 && !(await page.locator('body').textContent()).includes('FAST-ONE'));
    });
  } catch (e) {
    check('run', false, String(e.stack || e).split('\n').slice(0, 8).join(' | '));
  }
  check('no terminal output in the browser console', !logged.some((l) => /FAST-ONE|STEP-|LINE-|synthetic/.test(l)), logged.slice(0, 5).join(' | '));
  check('no page error', errors.length === 0, errors.slice(0, 3).join(' | '));
  await browser.close();
  console.log(`\n${count - bad}/${count} passed`);
  process.exit(bad ? 1 : 0);
})();
