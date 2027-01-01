// Host side of the proof: real Chrome + xterm.js 6.0.0 <-> the bridge in the container over stdio.
const { chromium } = require('playwright-core');
const { spawn, execFileSync } = require('child_process');
const fs = require('fs');
const SP = process.env.SP, OUT = process.env.OUT, PW = 'SYNTH-PTY-PROBE-7f3a';
const X = `${SP}/xterm`;
const py = (...a) => execFileSync('docker', ['exec', 'ahq-e0500', 'python3', ...a], { encoding: 'utf8' }).trim();
const procs = () => execFileSync('docker', ['exec', 'ahq-e0500', 'ps', '-eo', 'args'], { encoding: 'utf8' }).split('\n').filter((l) => /^(\/bin2\/)?opencode (serve|mini)/.test(l)).map((l) => l.split(' ').slice(0, 2).join(' ').replace('/bin2/', ''));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const check = (n, ok, d = '') => console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`);

(async () => {
  const sid = py('/work/seed.py', PW).split('\n').pop();
  const start = JSON.parse(py('/work/count.py', PW, sid));
  console.log('processes before', JSON.stringify(procs()), 'sessions', start.sessions);
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const page = await browser.newPage({ viewport: { width: 1100, height: 680 }, deviceScaleFactor: 2 });
  let sent = Buffer.alloc(0), bridge = null;
  const tell = (m) => bridge && bridge.stdin.write(JSON.stringify(m) + '\n');
  await page.exposeFunction('toBridge', tell);
  await page.setContent('<!doctype html><meta charset="utf-8"><body style="margin:0;background:#000"><div id="t" style="width:100vw;height:100vh"></div></body>');
  await page.addStyleTag({ path: `${X}/xterm-xterm-6.0.0/package/css/xterm.css` });
  await page.addScriptTag({ path: `${X}/xterm-xterm-6.0.0/package/lib/xterm.js` });
  await page.addScriptTag({ path: `${X}/xterm-addon-fit-0.11.0/package/lib/addon-fit.js` });
  const open = async () => {
    await page.evaluate(() => {
      window.term?.dispose();
      window.term = new Terminal({ fontFamily: 'monospace', fontSize: 14, scrollback: 2000 });
      window.fit = new FitAddon.FitAddon();
      term.loadAddon(fit);
      term.open(document.getElementById('t'));
      fit.fit();
      term.onData((data) => toBridge({ data }));
      term.onResize(({ cols, rows }) => toBridge({ cols, rows }));
      term.focus();
    });
    bridge = spawn('docker', ['exec', '-i', 'ahq-e0500', 'python3', '/work/bridge.py', PW, sid]);
    let rest = '';
    bridge.stdout.on('data', (d) => {
      rest += d;
      const lines = rest.split('\n'); rest = lines.pop();
      for (const l of lines) {
        const b = Buffer.from(l, 'base64');
        sent = Buffer.concat([sent, b]);
        page.evaluate((a) => term.write(new Uint8Array(a)), [...b]).catch(() => {});
      }
    });
    tell(await page.evaluate(() => ({ cols: term.cols, rows: term.rows })));
    await sleep(9000);
  };
  const text = () => page.evaluate(() => { const b = term.buffer.active; let s = ''; for (let i = 0; i < b.length; i++) s += b.getLine(i).translateToString(true) + '\n'; return s; });

  await open();
  let t = await text();
  check('the existing session is shown, from the runtime', t.includes('Halo dari sesi'));
  check('unicode is drawn', t.includes('漢') && t.includes('ünïcødé'));
  console.log('processes with the terminal', JSON.stringify(procs()));
  await page.screenshot({ path: `${OUT}/poc-terminal-attached.png` });
  await page.keyboard.type('Do not use any tool. Reply with the single word DARI-BROWSER.', { delay: 5 });
  await sleep(800); await page.keyboard.press('Enter');
  await sleep(14000);
  const after = JSON.parse(py('/work/count.py', PW, sid));
  check('keys from the browser reach that session, no new session', after.typed >= 1 && after.sessions === start.sessions, JSON.stringify(after));
  await page.screenshot({ path: `${OUT}/poc-terminal-input.png` });
  const before = await page.evaluate(() => [term.cols, term.rows]);
  const n = sent.length;
  await page.setViewportSize({ width: 700, height: 500 });
  await page.evaluate(() => fit.fit());
  await sleep(3000);
  const now = await page.evaluate(() => [term.cols, term.rows]);
  check('resize reaches the runtime, which redraws', now[0] < before[0] && sent.length > n, `${before} -> ${now}, ${sent.length - n} bytes`);
  await page.screenshot({ path: `${OUT}/poc-terminal-resized.png` });
  bridge.kill('SIGKILL'); try { execFileSync('docker', ['exec', 'ahq-e0500', 'pkill', '-f', 'opencode mini'], { stdio: 'ignore' }); } catch { /* already gone with its bridge */ }
  await sleep(1500);
  await page.setViewportSize({ width: 1100, height: 680 });
  await open();
  t = await text();
  check('after a reconnect the history is back', t.includes('Halo dari sesi') && t.includes('DARI-BROWSER'));
  check('the synthetic server password is in none of the bytes sent to the browser', !sent.includes(PW) && !(await text()).includes(PW), `${sent.length} bytes`);
  bridge.kill('SIGKILL'); try { execFileSync('docker', ['exec', 'ahq-e0500', 'pkill', '-f', 'opencode mini'], { stdio: 'ignore' }); } catch { /* already gone with its bridge */ }
  await browser.close();
})();
