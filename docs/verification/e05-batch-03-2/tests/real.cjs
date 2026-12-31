// E05 batch 3.2: control of a real agent from the browser. Real Chrome -> built UI -> Control Plane ->
// Executor -> OpenCode 2.5.1 (empty HOME, built-in free route), ONE native execution at a time.
// run.sh real real.cjs. The frames are made into the MP4 of the report.
const { open, sh, sleep } = require('../../e05-batch-02-1/tests/common.cjs');
const fs = require('fs');
const OUT = process.env.SHOTS;
const WS = '/work/ws/e07-ws';
const J = JSON.stringify;
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const spawns = () => Number(sh('cat /work/state/spawn-count.txt 2>/dev/null || echo 0'));
const files = () => sh(`ls ${WS}`).split('\n').filter(Boolean);
/** Processes of the workspace that are not there when nothing runs. */
const sleepers = () => Number(sh("pgrep -fc '^sleep 9[0-9]$' || true"));

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready } = ui;
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const commands = async (sid, type) => (await api('GET', `/sessions/${sid}/commands`)).body.commands.filter((c) => c.type === type);
  const frames = `${OUT}/frames`;
  fs.mkdirSync(frames, { recursive: true });
  const times = [];
  let busy = false;
  const recorder = setInterval(async () => {
    if (busy) return;
    busy = true;
    try {
      const at = Date.now();
      await page.screenshot({ path: `${frames}/${String(times.length).padStart(5, '0')}.jpg`, type: 'jpeg', quality: 60 });
      times.push(at);
    } catch { /* between two pages */ }
    busy = false;
  }, 500);
  const shot = async (name) => { await sleep(400); await page.screenshot({ path: `${OUT}/real-${name}.png` }); };
  const dock = () => page.locator('[data-dock]').first();
  const button = (name) => dock().getByRole('button', { name, exact: true });
  const inState = (kind, ms = 180000) => page.locator(`[data-dock][data-state="${kind}"]`).first().waitFor({ timeout: ms });
  const box = () => page.getByRole('textbox', { name: 'Instruksi' });
  const send = async (text) => { await box().fill(text); await box().press('Enter'); };
  const conversation = () => page.locator('[data-conversation-pane]').innerText();
  const over = (sid, k) => until(`attempt ${k} over`, async () => { const s = await get(sid); return s.attempts.length === k && s.attempts[k - 1].terminal ? s : null; }, 240000, 500);
  const limited = (s) => /usage limit|rate.?limit|quota/i.test(s.attempts.at(-1).output ?? '');
  const allowance = (s) => { if (limited(s)) throw new Error('E05-ERROR the free route of OpenCode has no allowance left'); return s; };

  try {
    await ui.signIn();
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    await page.getByRole('tab', { name: /Comms/ }).first().click();

    // 1. An instruction that needs permission: allowed once.
    await page.getByRole('textbox', { name: 'Instruksi pekerjaan' }).fill('Create a file named one.txt whose whole content is ONE. Do it by running exactly this shell command and nothing else: echo ONE > one.txt');
    await page.getByRole('form', { name: 'Sesi baru' }).locator('button[type=submit]').click();
    const sid = await until('created', async () => (await api('GET', '/sessions')).body.sessions[0]?.id, 30000);
    await inState('permission');
    check('R1 the real request is in the dock; nothing is written yet', !files().includes('one.txt'));
    await shot('01-permission');
    await button('Izinkan sekali').click();
    let s = await until('over', async () => {
      if (await button('Izinkan sekali').isVisible().catch(() => false)) await button('Izinkan sekali').click({ timeout: 1000 }).catch(() => {});
      const v = await get(sid);
      return v.attempts.at(-1).terminal ? v : null;
    }, 240000, 700);
    allowance(s);
    await inState('completed');
    check('R1 allowed once: the command ran, once', sh(`cat ${WS}/one.txt`) === 'ONE' && spawns() === 1, `${s.status}, spawns ${spawns()}`);
    const native = s.native_session_id;
    check('R2 the tool is shown with its real name', (await conversation()).includes('1 aktivitas tool'));
    await page.locator('[data-conversation] [data-tools] button').first().click();
    const named = await page.locator('[data-tool-status]').first().innerText();
    check('R2 name of the tool', /^shell: echo ONE/.test(named.trim()), named.replace(/\n/g, ' '));
    await shot('02-tool-name');

    // 2. A further instruction, refused.
    await send('Run exactly this shell command and nothing else: echo TWO > two.txt');
    await inState('permission');
    await button('Tolak').click();
    s = await over(sid, 2);
    await until('told', async () => (await conversation()).includes('Izin ditolak'), 20000);
    check('R3 refused: the command did not run, and it says "Izin ditolak"', !files().includes('two.txt'), s.attempts[1].phase);
    check('R3 the further instruction stayed in the same native session', s.native_session_id === native);
    await shot('03-refused');

    // 3. Stop while a real tool runs.
    await send('Run exactly this shell command in the foreground and wait for it to finish: sleep 97');
    await inState('permission');
    await button('Izinkan sekali').click();
    await until('tool runs', async () => sleepers() > 0, 60000, 300);
    await inState('running');
    await shot('04-tool-running');
    await button('Hentikan').evaluate((b) => { b.click(); b.click(); });
    s = await over(sid, 3);
    await inState('cancelled');
    await sleep(1500);
    check('R4 stopped while the tool ran: the process is gone, one stop', s.attempts[2].phase === 'CANCELLED' && sleepers() === 0 && (await commands(sid, 'session.stop')).length === 1, `${s.attempts[2].phase}, sleep processes ${sleepers()}`);
    await shot('05-stopped-tool');

    // 4. Stop while the model writes.
    await send('Do not use any tool. Count from 1 to 400 in Indonesian words, one per line.');
    await inState('running');
    await until('text', async () => (await page.locator('[data-conversation] [data-streaming]').count()) > 0, 90000, 200);
    await sleep(1500);
    await button('Hentikan').click();
    s = await over(sid, 4);
    await inState('cancelled');
    check('R5 stopped while it wrote', s.attempts[3].phase === 'CANCELLED', s.attempts[3].phase);
    await shot('06-stopped-writing');

    // 5. A further instruction after all that, with its answer lost.
    await page.route(`**/api/sessions/${sid}/messages`, async (route) => { await route.fetch(); await route.abort(); });
    const before = spawns();
    await send('Do not use any tool. Reply with the single word SELESAI.');
    s = await over(sid, 5);
    allowance(s);
    await until('draft gone', async () => (await box().inputValue()) === '', 20000);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await sleep(2000);
    check('R6 the answer to an instruction is lost: it ran once', spawns() === before + 1 && (await get(sid)).attempts.length === 5, `spawns +${spawns() - before}`);
    await shot('07-follow-up');

    // 6. The Control Plane goes away and comes back.
    sh("kill $(pgrep -f '^/bin2/agent-hq-server'); true");
    await until('old', async () => (await dock().locator('[data-fact="Data"]').innerText()) === 'Lama', 20000);
    await shot('08-old-data');
    require('child_process').execFileSync('docker', ['exec', '-d', process.env.AHQ_C, 'bash', '/work/cp.sh']);
    await until('fresh', async () => (await dock().locator('[data-fact="Data"]').innerText()) === 'Terkini', 60000);
    check('R7 after the server returns the data is current and nothing ran again', spawns() === before + 1);
  } catch (e) {
    check('walkthrough finished', false, String(e).split('\n')[0]);
    await shot('fail').catch(() => {});
  } finally {
    clearInterval(recorder);
    await sleep(600);
    fs.writeFileSync(`${frames}/times.json`, J(times));
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
    console.log(`TOTAL ${count} checks, ${bad} not ok; ${times.length} frames`);
    await ui.browser.close();
  }
  process.exit(bad ? 1 : 0);
})().catch((e) => { console.error(e); process.exit(1); });
