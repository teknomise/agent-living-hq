// E05 batch 3.3: the closing walkthrough, all from the browser. Real Chrome -> built UI -> Control
// Plane -> Executor -> OpenCode 2.5.1 (empty HOME, built-in free route), ONE native execution at a
// time. run.sh real walkthrough.cjs. The frames are made into the MP4 of the report.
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
  const shot = async (name) => { await sleep(700); await page.screenshot({ path: `${OUT}/walk-${name}.png` }); };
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
    check('01 signed in', (await page.locator('select[aria-label=Workspace]').count()) === 1);
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    await until('chosen', async () => (await page.locator('select[aria-label=Workspace]').inputValue()) === w, 20000).catch(() => {});
    check('02 workspace chosen', (await page.locator('select[aria-label=Workspace]').inputValue()) === w, await page.locator('select[aria-label=Workspace] option:checked').innerText());
    const tab = async (re) => { await page.getByRole('tab', { name: re }).first().click(); await sleep(700); };
    const newSession = async (prompt) => {
      await page.getByRole('textbox', { name: 'Instruksi pekerjaan' }).fill(prompt);
      await page.getByRole('form', { name: 'Sesi baru' }).locator('button[type=submit]').click();
    };

    await tab(/Comms/);
    await newSession('Do not use any tool. Reply with the single word SIAP.');
    const sid = await until('created', async () => (await api('GET', '/sessions')).body.sessions[0]?.id, 30000);
    let s = allowance(await over(sid, 1));
    check('03 a session was made and answered', s.status === 'completed' && spawns() === 1, `${s.status}, spawns ${spawns()}`);
    const native = s.native_session_id;

    await tab(/Office/);
    await page.waitForSelector(`[data-character="${sid}"]`, { timeout: 30000 });
    await sleep(2000);
    await page.locator(`[data-character="${sid}"]`).click({ force: true });
    await page.locator('[data-agent-card]').waitFor({ timeout: 20000 });
    check('04 the character of the session is opened from the Office', (await page.locator('[data-agent-card]').count()) === 1);
    await shot('04-office-character');
    await tab(/Comms/);
    await inState('completed');
    check('05 the same session is in Comms', (await page.locator(`[data-session-row="${sid}"][aria-current=true]`).count()) === 1);

    await send('Do not use any tool. Count from 1 to 60 in Indonesian words, one per line.');
    await inState('running');
    check('06 real work is running', (await get(sid)).attempts.length === 2);
    await until('streaming', async () => (await page.locator('[data-conversation] [data-streaming]').count()) > 0, 120000, 200);
    const early = (await conversation()).length;
    await shot('07-streaming');
    s = allowance(await over(sid, 2));
    await inState('completed');
    await until('whole answer', async () => (await conversation()).length > early, 20000).catch(() => {});
    const late = (await conversation()).length;
    check('07 the answer is seen arriving, then whole', late > early, `${early} -> ${late} characters`);

    await send('Run exactly this shell command and nothing else: echo ONE > one.txt');
    await inState('permission');
    check('08 nothing is written before the answer', !files().includes('one.txt'));
    await shot('08-permission');
    await button('Izinkan sekali').click();
    s = allowance(await until('over', async () => {
      if (await button('Izinkan sekali').isVisible().catch(() => false)) await button('Izinkan sekali').click({ timeout: 1000 }).catch(() => {});
      const v = await get(sid);
      return v.attempts.length === 3 && v.attempts[2].terminal ? v : null;
    }, 240000, 700));
    await inState('completed');
    check('08 allowed once: done', sh(`cat ${WS}/one.txt`) === 'ONE', s.attempts[2].phase);

    await send('Run exactly this shell command and nothing else: echo TWO > two.txt');
    await inState('permission');
    await button('Tolak').click();
    s = await over(sid, 4);
    await until('told', async () => (await conversation()).includes('Izin ditolak'), 20000);
    check('09 refused: "Izin ditolak"', !files().includes('two.txt'), s.attempts[3].phase);
    await shot('09-refused');
    check('10 the files are what was allowed and no more', sh(`cat ${WS}/one.txt`) === 'ONE' && !files().includes('two.txt'), J(files()));

    await send('Do not use any tool. What is the name of the file you wrote? Reply with the file name only.');
    s = allowance(await over(sid, 5));
    await inState('completed');
    await sleep(1500);
    // What the fifth instruction was answered with, as the screen shows it.
    const answer = ((await conversation()).split('Instruksi 5 ·')[1] ?? '').split('file name only.')[1] ?? '';
    check('11 a further instruction, in the same native session', s.native_session_id === native && answer.includes('one.txt'), J(answer.replace(/\n/g, ' ').slice(0, 80)));

    await send('Run exactly this shell command in the foreground and wait for it to finish: sleep 97');
    await inState('permission');
    await button('Izinkan sekali').click();
    await until('tool runs', async () => sleepers() > 0, 90000, 300);
    await inState('running');
    await shot('12-running');
    await button('Hentikan').click();
    s = await over(sid, 6);
    await inState('cancelled');
    await sleep(1500);
    check('12 stopped, proven: the process is gone, one stop', s.attempts[5].phase === 'CANCELLED' && sleepers() === 0 && (await commands(sid, 'session.stop')).length === 1, `${s.attempts[5].phase}, sleep processes ${sleepers()}`);
    await shot('12-stopped');

    const phases = s.attempts.map((a) => a.phase), ran = spawns();
    await page.reload(); await ready();
    await tab(/Comms/);
    await page.locator(`[data-session-row="${sid}"]`).click();
    await inState('cancelled');
    check('13 reloaded: nothing ran again', spawns() === ran);
    const shown = await page.locator('[data-conversation-pane]').innerText();
    s = await get(sid);
    check('14 history and state are the same after the reload', [1, 2, 3, 4, 5, 6].every((k) => shown.includes(`Instruksi ${k} ·`)) && J(s.attempts.map((a) => a.phase)) === J(phases), J(phases));
    await shot('14-history');

    await send('Run exactly this shell command in the foreground and wait for it to finish: sleep 25');
    await inState('permission');
    await button('Izinkan sekali').click();
    await until('tool runs', async () => sleepers() > 0 || Number(sh("pgrep -fc '^sleep 25$' || true")) > 0, 90000, 300);
    const before = spawns();
    await page.getByRole('button', { name: 'Sesi baru' }).first().click();
    await newSession('Do not use any tool. Reply with the single word ANTRE.');
    const second = await until('second', async () => (await api('GET', '/sessions')).body.sessions.find((x) => x.id !== sid)?.id, 30000);
    await until('queued', async () => (await get(second)).status === 'queued', 20000);
    await page.locator(`[data-session-row="${second}"][aria-current=true]`).waitFor({ timeout: 20000 });
    await page.locator('[data-dock][data-state="queued"], [data-dock][data-state="blocked"]').first().waitFor({ timeout: 20000 });
    check('15 the next session waits: one native execution at a time', spawns() === before, `spawns +${spawns() - before}`);
    await shot('15-queued');
    const first = await over(sid, 7);
    const next = allowance(await over(second, 1));
    await inState('completed');
    check('15 then it runs, once, after the first ended', next.status === 'completed' && spawns() === before + 1 && next.attempts[0].started_ms >= first.attempts[6].ended_ms, `${next.status}, started ${next.attempts[0].started_ms}, first ended ${first.attempts[6].ended_ms}`);
    await shot('15-ran');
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
