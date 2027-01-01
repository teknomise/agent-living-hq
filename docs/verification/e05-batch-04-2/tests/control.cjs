// E05 batch 4.2: T01-T20 on the Multi-Agent view. Real Chrome -> built UI -> Control Plane -> Executor ->
// SurrealDB, with the deterministic runtime of the backend tests (no model). Every session has its own
// payload. What happened is counted on the server side: spawns, command ledger, attempt ids, runtime log,
// files.
// usage: SP=<scratch> ../../e05-batch-03-3/tests/run.sh fake ../../e05-batch-04-2/tests/control.cjs
const { open, sh, sleep } = require('../../e05-batch-02-1/tests/common.cjs');
const { execFileSync } = require('child_process');
const C = process.env.AHQ_C, OUT = process.env.SHOTS;
const J = JSON.stringify;
const WS = '/work/ws/e07-ws';
const BASE = 'http://127.0.0.1:3919';
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const spawns = () => Number(sh('cat /work/state/spawn-count.txt 2>/dev/null || echo 0'));
const replies = () => Number(sh(`grep -c "^reply " ${WS}/.fake-oc.log || true`));
const file = (f) => sh(`cat ${WS}/${f} 2>/dev/null || echo -`);
const sql = (q) => sh(`echo ${J(q).replace(/\$/g, '\\$')} | /bin2/surreal sql --endpoint http://127.0.0.1:18002 -u root -p r4-synthetic --ns r4 --db r4 --hide-welcome`);

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready, context } = ui;
  const sent = [];
  context.on('request', (r) => { if (r.method() === 'POST' && r.url().includes('/api/')) sent.push(new URL(r.url()).pathname.replace('/api', '')); });
  // Sockets the page holds open now, by kind: those not closed, of the page as it is.
  await context.addInitScript(() => {
    window.__all = [];
    const Real = window.WebSocket;
    window.WebSocket = class extends Real {
      constructor(url, protocols) { super(url, protocols); window.__all.push(this); }
    };
  });
  const openSockets = () => page.evaluate(() => {
    const open = window.__all.filter((s) => s.readyState < 2).map((s) => s.url);
    return { workspace: open.filter((u) => u.includes('/ws/workspace')).length, stream: open.filter((u) => u.includes('session_id=')).length };
  });

  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const commands = async (sid) => (await api('GET', `/sessions/${sid}/commands`)).body.commands;
  const byType = async (sid, type) => (await commands(sid)).filter((c) => c.type === type);
  const status = (sid, want, ms = 60000) => until(`status ${want}`, async () => { const s = await get(sid); return s.status === want ? s : null; }, ms, 200);
  const over = (sid, k) => until(`attempt ${k} over`, async () => { const s = await get(sid); return s.attempts.length === k && s.attempts[k - 1].terminal ? s : null; }, 90000, 200);
  const shot = async (name, p = page) => { await sleep(300); await p.screenshot({ path: `${OUT}/${name}.png` }); };

  const panel = (sid, p = page) => p.locator(`[data-panel-session="${sid}"]`);
  const activate = async (sid, p = page) => { await panel(sid, p).locator('header h3').click(); await panel(sid, p).and(p.locator('[data-active]')).waitFor(); };
  const box = (sid, p = page) => panel(sid, p).getByRole('textbox', { name: 'Instruksi' });
  const send = async (sid, text, p = page) => { await activate(sid, p); await box(sid, p).fill(text); await box(sid, p).press('Enter'); };
  const button = (sid, name, p = page) => panel(sid, p).getByRole('button', { name, exact: true });
  // A change of a file whose content the runtime does not give is read before it is allowed: on a short
  // panel "Baca & putuskan" opens the whole request, on a tall one the card itself shows it.
  const approval = (sid, p = page) => panel(sid, p).getByRole('button', { name: /^(Izinkan sekali|Baca & putuskan)$/ });
  const allow = async (sid, card = panel(sid), twice = false) => {
    const read = card.getByRole('button', { name: 'Baca & putuskan' });
    let target = card.getByRole('button', { name: 'Izinkan sekali' });
    if (await read.count()) {
      await read.first().click();
      target = page.locator('[data-permission-window]').getByRole('button', { name: 'Izinkan sekali' });
    }
    await (twice ? target.first().dblclick() : target.first().click());
  };
  const talk = (sid, p = page) => panel(sid, p).locator('[data-conversation]').innerText();
  const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem('ahq.multi.v1.owner') ?? 'null'));
  const mode = async (label) => { await page.getByRole('button', { name: label, exact: true }).click(); await sleep(400); };
  const openMulti = async (p = page) => { await p.getByRole('tab', { name: /Multi/ }).first().click(); await p.waitForSelector('[data-multi]'); await sleep(600); };
  const arrange = async (ids, m = 'grid', p = page) => {
    await p.evaluate(([v]) => localStorage.setItem('ahq.multi.v1.owner', v), [J({ mode: m, slots: ids, active: 0, ratio: 0.5 })]);
    await p.reload(); await p.waitForSelector('select[aria-label=Workspace]');
    await openMulti(p);
    for (const id of ids.filter(Boolean)) await panel(id, p).locator('[data-conversation], [data-panel-brief]').waitFor({ timeout: 30000 });
  };
  /** The answer of the server is held back for `ms`; the server itself has it at once. */
  const hold = async (pattern, ms) => page.route(pattern, async (route) => {
    const answer = await route.fetch();
    await sleep(ms);
    await route.fulfill({ response: answer }).catch(() => {});
  });

  let w, n = 0;
  const made = [];
  const make = async (prompt) => {
    const r = await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: `e0542-ctl-${String(++n).padStart(4, '0')}` });
    if (!r.body?.id) throw new Error('create: ' + J(r.body));
    made.push(r.body.id);
    return r.body.id;
  };
  const scenario = async (name, fn) => {
    if (process.env.ONLY && !name.startsWith(process.env.ONLY)) return;
    console.log(`--- ${name}`);
    try { await fn(); } catch (e) {
      check(`${name}: finished`, false, String(e).split('\n').slice(0, 4).join(' | ').slice(0, 500));
      await shot(`fail-${name.split(' ')[0]}`).catch(() => {});
      sh('pkill -CONT -f "^/bin2/agent-hq-executor"; true');
      const listed = (await api('GET', '/sessions')).body?.sessions ?? [];
      for (const x of listed.filter((x) => !['completed', 'failed', 'cancelled'].includes(x.status))) await api('POST', `/sessions/${x.id}/cancel`, {}).catch(() => {});
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      await page.reload(); await ready();
    }
  };

  try {
    await ui.signIn();
    w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);

    // Four sessions with words of their own, each run once.
    const words = ['ALFA', 'BRAVO', 'CHARLIE', 'DELTA'];
    const ids = [];
    for (const [k, word] of words.entries()) {
      const sid = await make(`answer payload-${word}`);
      await over(sid, 1);
      ids.push(sid);
      void k;
    }
    const [a, b, c, d] = ids;
    let ran = spawns();

    await scenario('T01 four panels, four sessions', async () => {
      await openMulti();
      await arrange(ids);
      const texts = [];
      for (const sid of ids) texts.push(await talk(sid));
      check('T01 four panels, each with its own words only', texts.every((t, i) => t.includes(`payload-${words[i]}`) && words.every((o, j) => j === i || !t.includes(`payload-${o}`))));
      await shot('t01-grid');
    });

    await scenario('T02 four drafts', async () => {
      for (const [i, sid] of ids.entries()) { await activate(sid); await box(sid).fill(`draf-${words[i]}`); }
      await mode('Focus'); await mode('Split'); await mode('Grid');
      await panel(a).getByRole('button', { name: 'Pilihan panel' }).click();
      await page.getByRole('button', { name: /^Tukar dengan/ }).nth(1).click();
      await sleep(500);
      const got = [];
      for (const sid of ids) { await activate(sid); got.push(await box(sid).inputValue()); }
      check('T02 each draft stays with its session through layouts and a swap', J(got) === J(words.map((x) => `draf-${x}`)), J(got));
    });

    await scenario('T03 send from the second panel', async () => {
      await arrange(ids);
      const since = sent.length;
      await send(b, 'Create dua.txt containing exactly DUA.');
      await over(b, 2);
      await until('draft gone', async () => (await box(b).inputValue()) === '', 15000);
      const s = await get(b);
      const posts = sent.slice(since).filter((p) => p.endsWith('/messages'));
      check('T03 the instruction reached the second session only, once', J(posts) === J([`/sessions/${b}/messages`]) && s.attempts[1].prompt === 'Create dua.txt containing exactly DUA.' && file('dua.txt') === 'DUA' && spawns() === ran + 1, J(posts));
      const others = [];
      for (const sid of [a, c, d]) others.push((await get(sid)).attempts.length);
      check('T03 the other three sessions did not change', J(others) === '[1,1,1]', J(others));
      await activate(a);
      check('T03 and their drafts are untouched', (await box(a).inputValue()) === 'draf-ALFA');
      ran = spawns();
    });

    await scenario('T04 stop from the third panel', async () => {
      await send(c, 'HOLD payload-tiga');
      await status(c, 'running');
      await button(c, 'Hentikan').waitFor({ timeout: 30000 });
      const attempt = (await get(c)).attempts.at(-1).attempt_id;
      const since = sent.length;
      await button(c, 'Hentikan').click();
      const s = await status(c, 'cancelled');
      const stops = [];
      for (const sid of ids) stops.push((await byType(sid, 'session.stop')).length);
      check('T04 the third session stopped, on the attempt that ran', s.attempts.at(-1).attempt_id === attempt && s.attempts.at(-1).phase === 'CANCELLED' && J(sent.slice(since).filter((p) => p.endsWith('/cancel'))) === J([`/sessions/${c}/cancel`]));
      check('T04 one stop command in the ledger, on that session alone', J(stops) === '[0,0,1,0]' && (await byType(c, 'session.stop'))[0].attempt_id === attempt, J(stops));
      ran = spawns();
    });

    await scenario('T05 answer a permission in its panel', async () => {
      const before = replies();
      await send(d, 'ASK Create izin.txt containing exactly IZIN.');
      await approval(d).waitFor({ timeout: 30000 });
      check('T05 a change without its content is not allowed straight from the short card', (await button(d, 'Izinkan sekali').count()) === 0 && (await button(d, 'Baca & putuskan').count()) === 1);
      await send(a, 'Create antre.txt containing exactly ANTRE.');
      await status(a, 'queued');
      await button(a, 'Batalkan antrean').waitFor({ timeout: 30000 });
      check('T05 one panel asks, one waits and says its place', (await panel(d).locator('[data-panel-status]').innerText()) === 'Menunggu izin' && /Posisi dalam antrean Anda: 1/.test(await panel(a).innerText()));
      await shot('t05-permission-and-queue');

      // T16: leaving the queue from the Multi view.
      const attempt = (await get(a)).attempts.at(-1).attempt_id;
      await activate(a);
      await button(a, 'Batalkan antrean').click();
      const left = await status(a, 'cancelled');
      await sleep(1500);
      check('T16 the queued instruction is taken out and never runs', left.attempts.at(-1).attempt_id === attempt && left.attempts.at(-1).phase === 'CANCELLED' && spawns() === ran + 1 && file('antre.txt') === '-', `spawns +${spawns() - ran}`);
      check('T16 the one that asks still asks', (await get(d)).status === 'running' && (await approval(d).count()) === 1);

      const request = (await get(d)).pending_permissions[0];
      await activate(d);
      await allow(d, panel(d), true);
      await over(d, 2);
      const decisions = [];
      for (const sid of ids) decisions.push((await byType(sid, 'session.permission')).length);
      check('T05 one decision, for that request of that session', J(decisions) === '[0,0,0,1]' && (await byType(d, 'session.permission'))[0].target === request.id && replies() === before + 1 && file('izin.txt') === 'IZIN', `${J(decisions)} replies +${replies() - before}`);
      ran = spawns();
    });

    await scenario('T06 two requests at once', async () => {
      const before = replies();
      await send(a, 'ASK PAIR Create pasang.txt containing exactly PAIR.');
      await until('two cards', async () => (await panel(a).locator('[data-request-id]').count()) === 2, 30000);
      const requests = (await get(a)).pending_permissions;
      const second = requests.find((r) => r.resources[0] === 'OTHER.txt');
      const first = requests.find((r) => r.resources[0] === 'pasang.txt');
      await shot('t06-two-requests');
      await panel(a).locator(`[data-request-id="${second.id}"]`).getByRole('button', { name: 'Tolak' }).click();
      await until('one left', async () => (await panel(a).locator('[data-request-id]').count()) === 1, 30000);
      check('T06 the refused one is gone, the other still asks', (await panel(a).locator(`[data-request-id="${first.id}"]`).count()) === 1 && replies() === before + 1);
      await allow(a, panel(a).locator(`[data-request-id="${first.id}"]`));
      await over(a, 3);
      const decided = (await byType(a, 'session.permission')).map((x) => x.target).sort();
      check('T06 each decision carries its own request id', J(decided) === J([first.id, second.id].sort()) && replies() === before + 2, J(decided));
      ran = spawns();
    });

    await scenario('T07 swap while the answer is on its way', async () => {
      await arrange(ids);
      await hold(`**/api/sessions/${b}/messages`, 4000);
      await send(b, 'Create tukar.txt containing exactly TUKAR.');
      await panel(b).getByRole('button', { name: 'Pilihan panel' }).click();
      await page.getByRole('button', { name: /^Tukar dengan/ }).first().click();
      await sleep(400);
      await activate(b);
      // Either the box still says it is sending, or the session already runs it and says why nothing more can be sent.
      const offered = await panel(b).getByRole('button', { name: 'Kirim', exact: true }).and(page.locator(':enabled')).count();
      check('T07 after the swap nothing offers to send it again', offered === 0, (await panel(b).innerText()).slice(-160).replace(/\n/g, ' '));
      await over(b, 3);
      await sleep(4500);
      await page.unroute(`**/api/sessions/${b}/messages`);
      const counts = [];
      for (const sid of ids) counts.push((await get(sid)).attempts.length);
      check('T07 it ran once, in the session that was asked', file('tukar.txt') === 'TUKAR' && (await get(b)).attempts[2].prompt.includes('tukar.txt') && spawns() === ran + 1, J(counts));
      check('T07 no other panel was told anything', (await page.locator('[data-panel] [role=alert]').count()) === 0);
      ran = spawns();
    });

    await scenario('T08 close the panel while sending', async () => {
      await arrange(ids);
      await hold(`**/api/sessions/${b}/messages`, 5000);
      const since = sent.length;
      await send(b, 'Create tutup.txt containing exactly TUTUP.');
      await panel(b).getByRole('button', { name: 'Keluarkan dari panel' }).click();
      check('T08 the panel is gone', (await panel(b).count()) === 0);
      await page.getByRole('button', { name: 'Pilih sesi', exact: true }).click();
      await page.locator(`[data-pick="${b}"]`).click();
      await activate(b);
      await box(b).press('Enter').catch(() => {});
      await over(b, 4);
      await sleep(5500);
      await page.unroute(`**/api/sessions/${b}/messages`);
      check('T08 the agent was not stopped and the instruction left once', sent.slice(since).filter((p) => p.endsWith('/messages')).length === 1 && !sent.slice(since).some((p) => p.endsWith('/cancel')) && file('tutup.txt') === 'TUTUP' && spawns() === ran + 1);
      await until('draft gone', async () => (await box(b).inputValue()) === '', 10000).catch(() => {});
      check('T08 the sent words are not left to be sent again', (await box(b).inputValue()) === '');
      ran = spawns();
    });

    await scenario('T09 change the layout while a permission is asked', async () => {
      await arrange(ids);
      const before = replies();
      await send(c, 'ASK Create susun.txt containing exactly SUSUN.');
      await approval(c).waitFor({ timeout: 30000 });
      await activate(a);
      await mode('Focus');
      const brief = await panel(c).locator('[data-panel-brief]').innerText();
      check('T09 the side panel says it needs you, without a decision button', /izin/i.test(brief) && (await approval(c).count()) === 0, brief.replace(/\n/g, ' ').slice(0, 120));
      await shot('t09-focus-attention');
      await mode('Split'); await mode('Grid');
      check('T09 one card in the whole view', (await page.locator('[data-request-id]').count()) === 1);
      await activate(c);
      await allow(c);
      await over(c, 3);
      await until('indicator gone', async () => (await page.locator('[data-panel-attention]').count()) === 0, 15000);
      check('T09 answered once, and the indicator is gone when it is settled', replies() === before + 1 && file('susun.txt') === 'SUSUN');
      ran = spawns();
    });

    await scenario('T10 a late answer after the panel holds another session', async () => {
      await arrange([a, b, null, null], 'split');
      const before = spawns();
      await page.route(`**/api/sessions/${a}/messages`, async (route) => {
        await sleep(4000);
        await route.fulfill({ status: 409, json: { error: 'STALE_COMMAND', error_code: 'STALE_COMMAND', message: 'synthetic late refusal' } });
      });
      await send(a, 'Create lambat.txt containing exactly LAMBAT.');
      await panel(a).getByRole('button', { name: 'Pilihan panel' }).click();
      await page.getByRole('button', { name: 'Ganti sesi' }).click();
      await page.locator(`[data-pick="${c}"]`).click();
      await activate(c);
      await box(c).fill('draf-baru-C');
      await sleep(5500);
      await page.unroute(`**/api/sessions/${a}/messages`);
      check('T10 the panel that holds another session is not touched', (await panel(c).locator('[role=alert]').count()) === 0 && (await box(c).inputValue()) === 'draf-baru-C' && (await panel(b).locator('[role=alert]').count()) === 0);
      const top = await page.locator('span[role=alert]').allInnerTexts();
      check('T10 the message on top names the session it is about', top.length === 0 || top.every((t) => /^OpenCode \d+: /.test(t)), J(top));
      check('T10 nothing ran', spawns() === before && file('lambat.txt') === '-');
      await page.getByRole('button', { name: 'Pilih sesi', exact: true }).click();
      await page.locator(`[data-pick="${a}"]`).click();
      await activate(a);
      check('T10 the draft of the first session is still its own', (await box(a).inputValue()) === 'Create lambat.txt containing exactly LAMBAT.');
      await box(a).fill('');
    });

    await scenario('T11 two tabs on one session', async () => {
      await arrange(ids);
      const before = replies();
      await send(a, 'ASK Create duatab.txt containing exactly DUATAB.');
      await approval(a).waitFor({ timeout: 30000 });
      const other = await context.newPage();
      let paused = false;
      await other.route(new RegExp(`/api/sessions/${a}$`), (r) => (paused ? r.abort() : r.continue()));
      await other.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        server.onMessage((m) => { if (!paused) ws.send(m); });
      });
      await other.goto(BASE + '/'); await other.waitForSelector('select[aria-label=Workspace]');
      await openMulti(other);
      await activate(a, other);
      await approval(a, other).waitFor({ timeout: 30000 });
      paused = true;
      await activate(a);
      await allow(a);
      await over(a, 4);
      await button(a, 'Tolak', other).click({ timeout: 5000 }).catch(() => {});
      await sleep(3000);
      const told = await panel(a, other).innerText();
      check('T11 the second tab cannot decide again: one decision at the runtime', replies() === before + 1 && file('duatab.txt') === 'DUATAB' && (await byType(a, 'session.permission')).filter((x) => x.state !== 'REJECTED').length >= 1, `replies +${replies() - before}`);
      check('T11 and it is told so in that panel', (await panel(a, other).locator('[role=alert]').count()) > 0, told.slice(-200).replace(/\n/g, ' '));
      await shot('t11-second-tab', other);
      // An instruction from the old screen.
      ran = spawns();
      paused = false; await other.reload(); await other.waitForSelector('select[aria-label=Workspace]'); await openMulti(other);
      await activate(a, other);
      await box(a, other).waitFor({ timeout: 30000 });
      paused = true;
      await send(a, 'Create baru.txt containing exactly BARU.');
      await over(a, 5);
      await box(a, other).fill('Create usang.txt containing exactly USANG.');
      await box(a, other).press('Enter');
      await panel(a, other).locator('[role=alert]').first().waitFor({ timeout: 15000 });
      await sleep(2000);
      check('T11 an instruction from the old screen is refused and runs nothing', file('usang.txt') === '-' && spawns() === ran + 1 && (await get(a)).attempts.length === 5);
      await other.close();
      ran = spawns();
    });

    await scenario('T12 reload while it works', async () => {
      await arrange(ids);
      await send(b, 'HOLD payload-reload');
      await status(b, 'running');
      await button(b, 'Hentikan').waitFor({ timeout: 30000 });
      const before = await stored();
      await page.reload(); await ready(); await page.waitForSelector('[data-multi]');
      await button(b, 'Hentikan').waitFor({ timeout: 30000 });
      await until('live', async () => (await panel(b).locator('header').innerText()).includes('LIVE'), 20000);
      check('T12 layout and the running session are back; nothing ran again', J(await stored()) === J(before) && spawns() === ran + 1);
      const held = await openSockets();
      check('T12 only the running panel says LIVE; one stream and one workspace socket', (await page.locator('[data-panel] header', { hasText: 'LIVE' }).count()) === 1 && held.stream === 1 && held.workspace === 1, J(held));
      ran = spawns();
    });

    await scenario('T13 the server goes and comes back', async () => {
      await send(c, 'Create sambung.txt containing exactly SAMBUNG.');
      await status(c, 'queued');
      await button(c, 'Batalkan antrean').waitFor({ timeout: 30000 });
      sh("kill $(pgrep -f '^/bin2/agent-hq-server'); true");
      await until('old', async () => (await page.locator('[data-panel-connection="Terputus"]').count()) === 4, 30000);
      await activate(c);
      check('T13 cut off: the queue cannot be left from old data', await button(c, 'Batalkan antrean').isDisabled());
      await activate(b);
      check('T13 stop stays possible, a new instruction does not', !(await button(b, 'Hentikan').isDisabled()) && (await panel(b).locator('[data-send-block]').count()) === 1);
      await shot('t13-disconnected');
      execFileSync('docker', ['exec', '-d', C, 'bash', '/work/cp.sh']);
      await until('fresh', async () => (await page.locator('[data-panel-connection="Terputus"]').count()) === 0, 60000);
      await sleep(3000);
      check('T13 back: the same execution, nothing run twice', spawns() === ran && (await get(b)).status === 'running');
      await activate(b);
      await button(b, 'Hentikan').click();
      await status(b, 'cancelled');
      await over(c, 4);
      check('T13 the queued instruction then ran, once', file('sambung.txt') === 'SAMBUNG' && spawns() === ran + 1);
      ran = spawns();
    });

    await scenario('T17 Multi, Office, Comms', async () => {
      await arrange(ids);
      await send(d, 'HOLD payload-pindah');
      await status(d, 'running');
      await activate(a); await box(a).fill('draf-pindah-A');
      for (let i = 0; i < 4; i++) {
        await page.getByRole('tab', { name: /Office/ }).first().click(); await sleep(400);
        await page.getByRole('tab', { name: /Comms/ }).first().click(); await sleep(400);
        await openMulti();
      }
      check('T17 the arrangement and the draft are as they were', J((await stored()).slots) === J(ids) && (await box(a).inputValue()) === 'draf-pindah-A');
      const held = await openSockets();
      check('T17 nothing ran or stopped by moving around', spawns() === ran + 1 && (await get(d)).status === 'running' && held.stream <= 1 && held.workspace === 1, J(held));
      ran = spawns();
    });

    await scenario('T18 new activity does not take the focus', async () => {
      await activate(a);
      await box(a).focus();
      await box(a).fill('sedang-mengetik');
      const before = sent.length;
      await api('POST', `/sessions/${d}/cancel`, {});
      await status(d, 'cancelled');
      await api('POST', `/sessions/${b}/messages`, { prompt: 'ASK Create fokus.txt containing exactly FOKUS.', client_request_id: 'e0542-ctl-focus', attempt_id: (await get(b)).attempts.at(-1).attempt_id });
      await until('asked', async () => (await panel(b).locator('[data-panel-attention]').count()) === 1, 30000);
      await sleep(1000);
      const where = await page.evaluate(() => ({ panel: document.activeElement?.closest('[data-panel-session]')?.getAttribute('data-panel-session'), text: document.activeElement?.value }));
      check('T18 the cursor stays in the draft of the panel in use', where.panel === a && where.text === 'sedang-mengetik', J(where));
      check('T18 the other panel shows that it asks, with its decision', (await approval(b).count()) === 1 && (await panel(a).and(page.locator('[data-active]')).count()) === 1);
      check('T18 the page sent nothing of its own', sent.slice(before).filter((p) => !p.includes(`/sessions/${d}/cancel`) && !p.includes(`/sessions/${b}/messages`)).length === 0, J(sent.slice(before)));
      // Outside the layout: offered, not forced.
      await panel(b).getByRole('button', { name: 'Keluarkan dari panel' }).click();
      await page.locator('[data-outside="1"]').waitFor({ timeout: 10000 });
      check('T18 a request of a session outside the layout is announced', (await panel(a).locator('textarea').inputValue()) === 'sedang-mengetik');
      await page.locator('[data-outside]').click();
      await page.locator(`[data-pick="${b}"]`).click();
      await activate(b);
      await button(b, 'Tolak').click();
      await until('settled', async () => (await get(b)).attempts.at(-1).terminal, 60000);
      await until('announcement gone', async () => (await page.locator('[data-outside], [data-panel-attention]').count()) === 0, 15000).catch(() => {});
      check('T18 and the announcement goes when it is settled', (await page.locator('[data-outside]').count()) === 0 && file('fokus.txt') === '-');
      ran = spawns();
    });

    await scenario('T19 no connection is left behind', async () => {
      await arrange(ids);
      for (let i = 0; i < 10; i++) {
        const held = await make(`answer putar-${i}`);
        await over(held, 1);
        await arrange([held, ...ids.slice(1)]);
        await panel(held).getByRole('button', { name: 'Keluarkan dari panel' }).click();
        await mode('Focus'); await mode('Grid');
        await page.getByRole('tab', { name: /Comms/ }).first().click(); await openMulti();
      }
      await sleep(1500);
      const held = await openSockets();
      const opened = await page.evaluate(() => window.__all.length);
      check('T19 after ten rounds: one workspace socket and no stream without a running session', held.workspace === 1 && held.stream === 0, `${J(held)} of ${opened} opened since the last reload`);
      ran = spawns();
    });

    await scenario('T14 T15 another account', async () => {
      await arrange(ids);
      await activate(a); await box(a).fill('draf-rahasia-owner');
      sql("CREATE user_account SET principal='second', password_hash=(SELECT VALUE password_hash FROM user_account WHERE principal='owner')[0], created_ms=1;");
      await page.getByRole('button', { name: 'Logout' }).click();
      await page.waitForSelector('input[type=password]');
      // The second account, with the ids of the first planted in its own layout.
      await page.evaluate(([v]) => localStorage.setItem('ahq.multi.v1.second', v), [J({ mode: 'grid', slots: ids, active: 0, ratio: 0.5 })]);
      await page.fill('input[autocomplete=username]', 'second');
      await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
      await page.click('button[type=submit]');
      await ready();
      await openMulti();
      await until('emptied', async () => (await page.locator('[data-panel][data-empty]').count()) === 4, 30000).catch(() => {});
      const screen = await page.locator('body').innerText();
      const theirs = await api('GET', `/sessions/${a}`);
      check('T14 a session the account may not read: the panel is empty and the server says no', (await page.locator('[data-panel][data-empty]').count()) === 4 && [403, 404].includes(theirs.status), `${theirs.status}`);
      check('T15 nothing of the first account is on the screen, also no draft', !/payload-|draf-rahasia|duatab|dua\.txt/.test(screen));
      check('T15 the drafts of the first account are gone from the browser', !(await page.evaluate(() => JSON.stringify(sessionStorage) + JSON.stringify(localStorage))).includes('draf-rahasia'));
      check('T14 the planted ids are forgotten', J((await page.evaluate(() => JSON.parse(localStorage.getItem('ahq.multi.v1.second')))).slots) === '[null,null,null,null]');
      const denied = [];
      denied.push((await api('POST', `/sessions/${a}/cancel`, {})).status);
      denied.push((await api('POST', `/sessions/${a}/messages`, { prompt: 'Create curi.txt containing exactly C.', client_request_id: 'e0542-ctl-theft' })).status);
      check('T15 and its commands on the first account are refused', denied.every((s) => [403, 404].includes(s)) && file('curi.txt') === '-' && spawns() === ran, J(denied));
    });

    await scenario('T20 no double run, no wrong target', async () => {
      check('T20 every execution was asked for: spawns equal dispatched attempts', spawns() === ran);
      const rows = sql("SELECT count() FROM execution_attempt WHERE executor_session_id != NONE AND executor_session_id != '' GROUP ALL;");
      console.log('E0542 dispatched attempts: ' + rows.replace(/\s+/g, ' '));
      const counted = Number(rows.match(/count:\s*(\d+)/)?.[1]);
      check('T20 the registry holds as many dispatched attempts as processes were started', counted === spawns(), `${counted} vs ${spawns()}`);
    });
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | ').slice(0, 400));
  } catch (e) {
    check('script', false, String(e).slice(0, 900));
    await page.screenshot({ path: `${OUT}/99-trouble.png` }).catch(() => {});
  }
  await ui.browser.close();
  console.log(`TOTAL ${count} checks, ${bad} not ok`);
  process.exit(bad ? 1 : 0);
})();
