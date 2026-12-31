// E05 batch 3.1 walkthrough: real Chrome -> built UI -> Control Plane -> Executor -> OpenCode 2.5.1
// (empty HOME, built-in free route), one disposable workspace, ONE native execution at a time.
// Everything the user does goes through the Communication workspace.
const { open, sh, sleep } = require('../../e05-batch-02-1/tests/common.cjs');
const { execFileSync } = require('child_process');
const fs = require('fs');
const C = process.env.AHQ_C, OUT = process.env.SHOTS;
const J = JSON.stringify;
let bad = 0;
let count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready } = ui;
  // What the stream of a running attempt delivered to the page, and when.
  const streamed = [];
  page.on('websocket', (ws) => {
    if (!ws.url().includes('/api/ws?session_id=')) return;
    streamed.push({ at: Date.now(), kind: 'open' });
    ws.on('framereceived', ({ payload }) => {
      try {
        const f = JSON.parse(String(payload));
        if (f.kind === 'event' && f.event.payload?.event?.type === 'session.text.delta') streamed.push({ at: Date.now(), kind: 'delta' });
        if (f.kind === 'snapshot') streamed.push({ at: Date.now(), kind: 'snapshot' });
      } catch { /* not a frame of ours */ }
    });
  });
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const spawns = () => Number(sh('cat /work/state/spawn-count.txt'));
  const frames = `${OUT}/frames`;
  fs.mkdirSync(frames, { recursive: true });
  const times = [];
  let busy = false, recording = true;
  const recorder = setInterval(async () => {
    if (busy || !recording) return;
    busy = true;
    try {
      const at = Date.now();
      await page.screenshot({ path: `${frames}/${String(times.length).padStart(5, '0')}.jpg`, type: 'jpeg', quality: 60 });
      times.push(at);
    } catch { /* between two pages */ }
    busy = false;
  }, 500);
  const shot = async (name) => { await sleep(300); await page.screenshot({ path: `${OUT}/real-${name}.png` }); };

  const view = () => page.evaluate(() => ({
    users: document.querySelectorAll('[data-conversation] [data-message="user"]').length,
    agents: document.querySelectorAll('[data-conversation] [data-message="agent"]').length,
    streaming: document.querySelectorAll('[data-conversation] [data-streaming]').length,
    length: document.querySelector('[data-conversation]')?.innerText.length ?? 0,
    text: document.querySelector('[data-conversation]')?.innerText ?? '',
    tools: [...document.querySelectorAll('[data-conversation] [data-tools]')].map((e) => e.getAttribute('data-tools')),
    notices: document.querySelectorAll('[data-conversation] [data-notice]').length,
  }));
  const tab = async (re) => { await page.getByRole('tab', { name: re }).first().click(); await sleep(500); };
  const box = () => page.getByRole('textbox', { name: 'Instruksi' });
  const send = async (text) => {
    await box().waitFor({ timeout: 60000 });
    await box().fill(text);
    await box().press('Enter');
  };
  const allow = () => page.getByRole('button', { name: 'Izinkan sekali' }).first();
  const deny = () => page.getByRole('button', { name: 'Tolak' }).first();
  const over = (sid, n) => until(`instruction ${n} over`, async () => {
    const s = await get(sid);
    return s.attempts.length === n && s.attempts[n - 1].terminal ? s : null;
  }, 240000);
  /** Answers every permission request with yes until the instruction is over. */
  const allowUntilOver = async (sid, n) => until(`instruction ${n} allowed`, async () => {
    if (await allow().isVisible().catch(() => false)) { await allow().click().catch(() => {}); await sleep(800); }
    const s = await get(sid);
    return s.attempts.length === n && s.attempts[n - 1].terminal ? s : null;
  }, 240000, 500);
  /** The limit of the free route ends a run; say so instead of failing checks that need an answer. */
  const limited = (s) => /usage limit|rate.?limit|quota/i.test(s.attempts.at(-1).output ?? '');

  try {
    await ui.signIn();
    const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    await tab(/Comms/);

    // 1. A new session from the form, then from its character in the Office back to the conversation.
    await page.getByRole('textbox', { name: 'Instruksi pekerjaan' }).fill('Create a file named one.txt whose whole content is ONE. Do it by running exactly this shell command and nothing else: echo ONE > one.txt');
    await page.getByRole('form', { name: 'Sesi baru' }).locator('button[type=submit]').click();
    const one = await until('created', async () => (await api('GET', '/sessions')).body.sessions[0]?.id, 30000);
    await allow().waitFor({ timeout: 150000 });
    let v = await view();
    check('7a a real permission request is in the conversation; the tool waits and is not shown as done', v.tools.join() === 'waiting', J(v.tools));
    await shot('01-permission');
    await tab(/Office/);
    await page.waitForSelector(`[data-character="${one}"]`, { timeout: 30000 });
    await sleep(2500);
    await page.locator(`[data-character="${one}"]`).click({ force: true });
    await page.locator('[data-agent-card]').getByRole('button', { name: 'Buka percakapan' }).click();
    await sleep(800);
    check('1 from the Office the conversation of that session opens', (await page.locator(`[data-session-row="${one}"][aria-current=true]`).count()) === 1);
    await allow().click();
    let s = await allowUntilOver(one, 1);
    if (limited(s)) throw new Error('E05-ERROR the free route of OpenCode has no allowance left');
    check('7b allowed once: the tool ran', sh('cat /work/ws/e07-ws/one.txt') === 'ONE' && s.status === 'completed', s.status);
    const native = s.native_session_id;
    await until('tools done', async () => (await view()).tools.join() === 'done', 20000);
    await page.locator('[data-conversation] [data-tools] button').first().click();
    await page.locator('[data-tool-status="done"] button').first().click();
    check('6 the finished tool opens and shows what it did', (await page.locator('[data-tool-status="done"]').first().innerText()).includes('echo ONE'));
    await shot('02-tool-done');

    // 3., 4., 8. A follow-up from the composer, answered as a stream, in the same native session.
    await box().click();
    await page.keyboard.type('Do not use any tool. Answer in Indonesian.');
    await page.keyboard.press('Shift+Enter');
    await page.keyboard.type('Write a TypeScript function add(a, b) in a fenced code block, then explain it in about 200 words.');
    await page.keyboard.press('Enter');
    // Every change of the arriving answer as the page drew it.
    await page.evaluate(() => {
      window.__grown = [];
      new MutationObserver(() => {
        const n = document.querySelector('[data-conversation] [data-streaming]')?.textContent.length;
        if (n && n !== window.__grown.at(-1)?.n) window.__grown.push({ n, at: Date.now() });
      }).observe(document.querySelector('main'), { subtree: true, childList: true, characterData: true, attributes: true });
    });
    const sentAt = Date.now();
    await until('second attempt', async () => (await get(one)).attempts.length === 2, 30000);
    await until('answered', async () => (await get(one)).attempts[1].terminal, 240000, 250);
    const grown = await page.evaluate(() => window.__grown);
    s = await get(one);
    if (limited(s)) throw new Error('E05-ERROR the free route of OpenCode has no allowance left');
    const steps = grown.length;
    const emitted = (s.attempts[1].output ?? '').split('\n').filter((l) => l.includes('session.text.delta')).map((l) => JSON.parse(l).created);
    const got = streamed.filter((f) => f.at >= sentAt);
    const deltas = got.filter((f) => f.kind === 'delta');
    console.log(`E05-STREAM runtime deltas=${emitted.length} over ${emitted.length ? emitted.at(-1) - emitted[0] : 0} ms; browser: ${got.filter((f) => f.kind === 'open').length} sockets, ${got.filter((f) => f.kind === 'snapshot').length} snapshots, ${deltas.length} delta frames over ${deltas.length ? deltas.at(-1).at - deltas[0].at : 0} ms; attempt took ${s.attempts[1].ended_ms - s.attempts[1].started_ms} ms; page drew ${grown.length} lengths over ${grown.length ? grown.at(-1).at - grown[0].at : 0} ms (${grown.map((g) => g.n).join(' ')})`);
    check('4 the answer arrived piece by piece', steps >= 3, `${steps} different lengths drawn while running`);
    check('8 the follow-up went to the same native session', s.native_session_id === native && s.attempts[1].native_session_id === native, `${native} / ${s.attempts[1].native_session_id}`);
    check('3 the instruction reached the runtime with its two lines', s.attempts[1].prompt.includes('\n') && spawns() === 2, String(spawns()));
    await sleep(1500);
    const code = page.locator('[data-code-block]').first();
    await code.waitFor({ timeout: 15000 });
    await ui.context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: 'http://127.0.0.1:3919' });
    await code.scrollIntoViewIfNeeded();
    await code.getByRole('button', { name: 'Salin' }).click();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    check('5 the code of the real answer is copied', /add/.test(copied) && !copied.includes('```'), J(copied.slice(0, 60)));
    await shot('03-code-block');

    // 9. Reload in the middle of a run, then the Control Plane goes away and comes back.
    await send('Do not use any tool. Count from 1 to 60 in Indonesian words, one per line.');
    await until('third running', async () => (await view()).streaming === 1, 60000, 200);
    await sleep(1500);
    await page.reload(); await ready();
    await page.waitForSelector('[data-conversation] [data-message="agent"]', { timeout: 30000 });
    await sleep(1000);
    v = await view();
    check('9 a reload in the middle of a run shows each instruction once', v.users === 3 && v.agents <= 3, `${v.users}/${v.agents}`);
    await shot('04-after-reload');
    await over(one, 3);
    await sleep(2000);
    const before = await view();
    sh("kill $(pgrep -f '^/bin2/agent-hq-server'); true");
    await page.getByText('DATA LAMA').first().waitFor({ timeout: 20000 });
    await sleep(1500);
    check('12 while the server is gone the history stays and it says old data', (await view()).users === 3);
    await shot('05-disconnected');
    execFileSync('docker', ['exec', '-d', C, 'bash', '/work/cp.sh']);
    await until('back', async () => (await page.getByText('DATA LAMA').count()) === 0, 60000);
    await sleep(2000);
    v = await view();
    check('9 after the reconnection nothing is doubled or lost', v.users === before.users && v.agents === before.agents && spawns() === 3, `${before.users}/${before.agents} -> ${v.users}/${v.agents}`);

    // 7. Reject.
    await send('Run exactly this shell command and nothing else: echo TWO > two.txt');
    await deny().waitFor({ timeout: 150000 });
    await deny().click();
    s = await over(one, 4);
    await sleep(2000);
    v = await view();
    check('7c rejected: the command did not run', sh('ls /work/ws/e07-ws').split('\n').includes('two.txt') === false, sh('ls /work/ws/e07-ws'));
    check('7c and the tool is not shown as done or running', !['done', 'running', 'waiting'].includes(v.tools.at(-1)), J(v.tools));
    await shot('06-rejected');

    // 2., 10. A second session: its own conversation and its own draft.
    await box().fill('draf untuk sesi pertama');
    const made = await api('POST', '/sessions', { workspace_id: w, prompt: 'Do not use any tool. Reply with the single word DUA.', client_request_id: 'e0531-walk-0002' });
    const two = made.body.id;
    await page.locator(`[data-session-row="${two}"]`).waitFor({ timeout: 30000 });
    await page.locator(`[data-session-row="${two}"]`).click();
    await until('two over', async () => ['completed', 'failed'].includes((await get(two)).status), 240000);
    await sleep(1500);
    v = await view();
    check('2 the other session shows its own conversation only', v.users === 1 && !v.text.includes('echo ONE'));
    check('10 and starts with its own empty draft', (await box().inputValue()) === '');
    await box().fill('draf sesi kedua');
    await page.locator(`[data-session-row="${one}"]`).click();
    await sleep(800);
    check('10 the first draft is still there', (await box().inputValue()) === 'draf untuk sesi pertama');
    await page.reload(); await ready();
    await box().waitFor({ timeout: 30000 });
    check('10 also after a reload', (await box().inputValue()) === 'draf untuk sesi pertama');
    await page.locator('[data-conversation]').evaluate((e) => { e.scrollTop = 0; });
    await shot('07-long-conversation-top');
    await page.locator('[data-conversation]').evaluate((e) => { e.scrollTop = e.scrollHeight; });

    await page.getByRole('button', { name: 'Detail sesi' }).click();
    await page.getByText('Detail teknis').click();
    check('the native id is under the technical details', (await page.locator('[data-detail-panel]').innerText()).includes(native));
    await shot('08-details');
    await page.getByRole('button', { name: 'Tutup detail sesi' }).click();
    for (const [w2, h] of [[1280, 800], [768, 1024], [390, 844]]) {
      recording = false;
      while (busy) await sleep(50);
      await page.setViewportSize({ width: w2, height: h });
      await sleep(600);
      if (w2 < 768) await page.getByRole('button', { name: 'Tutup daftar sesi' }).click({ timeout: 1500 }).catch(() => {});
      await shot(`09-comms-${w2}x${h}`);
    }
    check('one native execution per instruction, never two at once', spawns() === 5, String(spawns()));
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
  } catch (e) {
    check('script', false, String(e).slice(0, 900));
    await page.screenshot({ path: `${OUT}/real-99-trouble.png` }).catch(() => {});
  }
  recording = false;
  clearInterval(recorder);
  await sleep(800);
  fs.writeFileSync(`${frames}/times.json`, J(times));
  await ui.browser.close();
  console.log(`${count - bad} of ${count} checks passed (real OpenCode)`);
  process.exit(bad ? 1 : 0);
})();
