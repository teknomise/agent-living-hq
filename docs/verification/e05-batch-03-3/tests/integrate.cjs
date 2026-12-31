// E05 batch 3.3: the review findings, and the integrated journeys, in real Chrome against the built
// UI, Control Plane, Executor and SurrealDB with the deterministic runtime of the backend tests
// (run.sh fake integrate.cjs). Late and lost answers are made by holding the answer of a request the
// server has already taken. Effects are counted on the server: spawns, sessions, ledger, files, processes.
const { open, sh, sleep } = require('../../e05-batch-02-1/tests/common.cjs');
const { execFileSync } = require('child_process');
const C = process.env.AHQ_C, OUT = process.env.SHOTS;
const J = JSON.stringify;
const WS = '/work/ws/e07-ws';
const BASE = 'http://127.0.0.1:3919';
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const spawns = () => Number(sh('cat /work/state/spawn-count.txt 2>/dev/null || echo 0'));
const exists = (f) => sh(`test -e ${WS}/${f} && echo y || echo n`) === 'y';
const alive = (pid) => sh(`kill -0 ${pid} 2>/dev/null && echo y || echo n`) === 'y';
const posted = /\/api\/sessions$/;
const requests = '**/api/requests/**';

(async () => {
  let ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready, context } = ui;
  // Asked beside the page, so that what is held back from the page is still read here.
  const server = async (p) => (await context.request.get(BASE + '/api' + p)).json();
  const sessions = async () => (await server('/sessions')).sessions;
  const get = (sid) => server(`/sessions/${sid}`);
  const status = (sid, want, ms = 40000) => until(`status ${want}`, async () => { const s = await get(sid); return s.status === want ? s : null; }, ms, 200);
  const over = (sid, k) => until(`attempt ${k} over`, async () => { const s = await get(sid); return s.attempts.length === k && s.attempts[k - 1].terminal ? s : null; }, 60000, 200);
  const shot = async (name, p = page) => { await sleep(400); await p.screenshot({ path: `${OUT}/${name}.png` }); };
  const dock = (p = page) => p.locator('[data-dock]').first();
  const inState = (kind, p = page, ms = 30000) => p.locator(`[data-dock][data-state="${kind}"]`).first().waitFor({ timeout: ms });
  const button = (name, p = page) => dock(p).getByRole('button', { name, exact: true });
  const box = (p = page) => p.getByRole('textbox', { name: 'Instruksi' });
  const conversation = (p = page) => p.locator('[data-conversation]').first().innerText();
  const tab = async (re, p = page) => { await p.getByRole('tab', { name: re }).first().click(); await sleep(500); };
  const row = (sid, p = page) => p.locator(`[data-session-row="${sid}"]`);
  const chosen = (p = page) => p.locator('[data-session-row][aria-current=true]').first().getAttribute('data-session-row');
  const select = async (sid, p = page) => { await row(sid, p).click(); await p.locator(`[data-session-row="${sid}"][aria-current=true]`).waitFor(); await sleep(300); };
  const form = () => page.getByRole('form', { name: 'Sesi baru' });
  const words = () => page.getByRole('textbox', { name: 'Instruksi pekerjaan' });
  const submit = () => form().locator('button[type=submit]');
  const newSession = () => page.getByRole('button', { name: 'Sesi baru' }).first().click();
  let w, n = 0;
  const id = () => `e0533-int-${String(++n).padStart(4, '0')}`;
  const make = async (prompt, open = true) => {
    const made = await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: id() });
    if (!made.body?.id) throw new Error('create: ' + J(made.body));
    await row(made.body.id).waitFor({ timeout: 30000 });
    if (open) await select(made.body.id);
    return made.body.id;
  };
  // The second folder, registered once.
  let otherId;
  const other = async () => (otherId ??= (await api('POST', '/workspaces', { name: 'e07-other' })).body.id);
  // WCAG 2.1 A and AA, on what is on the screen now.
  const axe = async (what, include) => {
    if (!(await page.evaluate(() => Boolean(window.axe)))) await page.addScriptTag({ path: require.resolve('axe-core') });
    const found = await page.evaluate(async (include) => (await window.axe.run(include ? { include } : document, { runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'] })).violations.map((v) => `${v.id}[${v.impact}] ${v.nodes.slice(0, 3).map((n) => n.target.join(' ')).join(', ')}`), include);
    check(`A11Y ${what}: no WCAG violation`, found.length === 0, found.join(' | '));
  };
  const stopClean = async (sid) => { await api('POST', `/sessions/${sid}/cancel`, {}); await status(sid, 'cancelled', 60000); };
  // The answer of a request the server has taken, kept back until release() is called.
  const holdAnswer = async (url) => {
    let release, taken;
    const gate = new Promise((r) => (release = r));
    const arrived = new Promise((r) => (taken = r));
    await page.route(url, async (route) => {
      if (route.request().method() !== 'POST') return route.continue();
      const response = await route.fetch();
      taken();
      await gate;
      await route.fulfill({ response }).catch(() => {});
    });
    return { arrived, release: async () => { release(); await sleep(1500); await page.unroute(url); } };
  };
  const lose = async (route) => { if (route.request().method() !== 'POST') return route.continue(); await route.fetch(); await route.abort(); };
  const scenario = async (name, fn) => {
    if (process.env.ONLY && !process.env.ONLY.split(',').some((o) => name.startsWith(o))) return;
    console.log(`--- ${name}`);
    try { await fn(); } catch (e) {
      check(`${name}: finished`, false, String(e).split('\n').slice(0, 6).join(' | '));
      await shot(`fail-${name.split(' ')[0]}`).catch(() => {});
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      for (const x of (await sessions()).filter((x) => !['completed', 'failed', 'cancelled'].includes(x.status))) await api('POST', `/sessions/${x.id}/cancel`, {}).catch(() => {});
      await page.reload(); await ready(); await tab(/Comms/);
    }
  };

  try {
    await ui.signIn();
    w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);
    await tab(/Comms/);

    // First: the screen has no session yet.
    await scenario('F2 the stream shows the new session before the answer does', async () => {
      await tab(/Office/);
      await newSession();
      await words().fill('Create first.txt containing exactly F.');
      const held = await holdAnswer(posted);
      await submit().click();
      await held.arrived;
      await until('listed', async () => (await sessions()).length === 1, 20000);
      await sleep(3000);
      await held.release();
      await sleep(2000);
      check('F2 the sent form is closed; it cannot be sent a second time', (await form().count()) === 0 && (await sessions()).length === 1 && spawns() === 1, `form ${await form().count()}, sessions ${(await sessions()).length}, spawns ${spawns()}`);
      await shot('f2-form-closed');
      await over((await sessions())[0].id, 1);
    });

    await scenario('F1 the answer to a new session is lost and the second question fails', async () => {
      await tab(/Comms/);
      const made = (await sessions()).length, ran = spawns();
      let asked = 0;
      await page.route(requests, (r) => (++asked === 1 ? r.continue() : r.abort()));
      await page.route(posted, lose);
      await newSession();
      await words().fill('Create f1.txt containing exactly F.');
      await submit().click();
      await sleep(6000);
      await page.unroute(posted);
      // What a user does with a form that is still there.
      if ((await form().count()) > 0 && (await submit().isEnabled())) await submit().click();
      await sleep(4000);
      await page.unroute(requests);
      check('F1 one session and one execution', (await sessions()).length === made + 1 && spawns() === ran + 1, `sessions +${(await sessions()).length - made}, spawns +${spawns() - ran}, asked ${asked}`);
    });

    await scenario('F3 sent words, another tab, reload, and the question still fails', async () => {
      const sid = await make('answer f3');
      await over(sid, 1);
      await inState('completed');
      const ran = spawns();
      await page.route(`**/api/sessions/${sid}/messages`, lose);
      await page.route(requests, (r) => r.abort());
      await box().fill('Create f3.txt containing exactly T.'); await box().press('Enter');
      await over(sid, 2);
      const other = await context.newPage();
      await other.goto(BASE); await other.waitForSelector('select[aria-label=Workspace]');
      await sleep(2000);
      await other.close();
      await page.unroute(`**/api/sessions/${sid}/messages`);
      await page.reload(); await ready(); await tab(/Comms/); await select(sid);
      await inState('completed');
      const draft = await box().inputValue();
      if (draft) await box().press('Enter');
      await sleep(4000);
      await page.unroute(requests);
      const s = await get(sid);
      check('F3 the kept words sent again run nothing twice', s.attempts.length === 2 && spawns() === ran + 1, `draft ${J(draft)}, attempts ${s.attempts.length}, spawns +${spawns() - ran}`);
    });

    await scenario('F4a a late answer, after the user went to another session', async () => {
      const away = await make('answer f4-away');
      await over(away, 1);
      const held = await holdAnswer(posted);
      await newSession();
      await words().fill('answer f4-late');
      await submit().click();
      await held.arrived;
      await select(away);
      await held.release();
      check('F4a the choice of the user stays', (await chosen()) === away, `chosen ${await chosen()}`);
    });

    await scenario('F4b a late answer, while a second form is half typed', async () => {
      const away = await make('answer f4-again');
      await over(away, 1);
      const made = (await sessions()).length;
      const held = await holdAnswer(posted);
      await newSession();
      await words().fill('answer f4-form-one');
      await submit().click();
      await held.arrived;
      await select(away);
      await newSession();
      await words().fill('half typed second');
      await held.release();
      check('F4b the second form and its words stay; one session was made', (await form().count()) === 1 && (await words().inputValue()) === 'half typed second' && (await sessions()).length === made + 1, `form ${await form().count()}`);
      await shot('f4b-second-form');
      await select(away);
    });

    await scenario('F4c resending from the notice, then going elsewhere', async () => {
      const away = await make('answer f4-resend');
      await over(away, 1);
      // Never reaches the server: it stays unanswered and is offered again.
      await page.route(posted, (r) => (r.request().method() === 'POST' ? r.abort() : r.continue()));
      await newSession();
      await words().fill('answer f4-resent');
      await submit().click();
      const again = page.getByRole('button', { name: /Kirim ulang/ }).first();
      await again.waitFor({ timeout: 20000 });
      await page.unroute(posted);
      const held = await holdAnswer(posted);
      await again.click();
      await held.arrived;
      await select(away);
      await held.release();
      check('F4c the late answer does not take the user away', (await chosen()) === away, `chosen ${await chosen()}`);
    });

    await scenario('F4d a late answer, after the words in the form were changed', async () => {
      const made = (await sessions()).length;
      const held = await holdAnswer(posted);
      await newSession();
      await words().fill('answer f4-edit');
      await submit().click();
      await held.arrived;
      await words().fill('changed while waiting');
      await held.release();
      check('F4d the changed words stay', (await form().count()) === 1 && (await words().inputValue()) === 'changed while waiting' && (await sessions()).length === made + 1, `form ${await form().count()}`);
    });

    await scenario('F4e the answer to an earlier new session, while a later one is under way', async () => {
      const away = await make('answer f4-two');
      await over(away, 1);
      const release = [], taken = [];
      await page.route(posted, async (route) => {
        if (route.request().method() !== 'POST') return route.continue();
        const response = await route.fetch();
        const n = taken.length;
        const gate = new Promise((r) => (release[n] = r));
        taken.push(true);
        await gate;
        await route.fulfill({ response }).catch(() => {});
      });
      await newSession();
      await words().fill('answer f4-earlier');
      await submit().click();
      await until('first taken', async () => taken.length === 1, 20000);
      // A further instruction elsewhere frees the form button again.
      await select(away);
      await box().fill('answer f4-between'); await box().press('Enter');
      await over(away, 2);
      await newSession();
      await words().fill('answer f4-later');
      await submit().click();
      await until('second taken', async () => taken.length === 2, 20000);
      release[0]();
      await sleep(2000);
      const early = { form: await form().count(), words: (await form().count()) ? await words().inputValue() : null, chosen: await chosen() };
      release[1]();
      await sleep(2000);
      await page.unroute(posted);
      check('F4e the earlier answer does not close the later form or choose a session for it', early.form === 1 && early.words === 'answer f4-later' && early.chosen === away, J(early));
    });

    await scenario('R1 a slow answer does not put older data over newer', async () => {
      const sid = await make('answer r1');
      await over(sid, 1);
      await inState('completed');
      const held = await holdAnswer(`**/api/sessions/${sid}/messages`);
      await box().fill('Create r1.txt containing exactly R.'); await box().press('Enter');
      await held.arrived;
      await over(sid, 2);
      await inState('completed');
      await until('answer shown', async () => (await conversation()).includes('r1.txt'), 20000);
      const before = await conversation();
      // From here on only what the page already has, and the held answer, can be shown.
      await page.route(new RegExp(`/api/sessions/${sid}$`), (r) => r.abort());
      await held.release();
      const state = await dock().getAttribute('data-state');
      const after = await conversation();
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      check('R1 the state and the conversation stay as new as they were', state === 'completed' && after.length >= before.length, `state ${state}, text ${before.length} -> ${after.length}`);
    });

    await scenario('R2 the chosen session is not yet in what a reloaded page has', async () => {
      const first = await make('answer r2-one', false);
      await over(first, 1);
      const two = await make('answer r2-two');
      await over(two, 1);
      const tabbed = await context.newPage();
      // Everything about the chosen session is kept from this tab while `hide`; the others arrive.
      let hide = false, release;
      const gate = new Promise((r) => (release = r));
      const sockets = [];
      const strip = (text) => JSON.stringify(JSON.parse(text), (k, v) => (Array.isArray(v) ? v.filter((x) => x?.id !== first && x !== first) : v));
      await tabbed.routeWebSocket(/\/api\/ws\/workspace/, (ws) => {
        const backend = ws.connectToServer();
        sockets.push(ws);
        backend.onMessage((m) => ws.send(hide ? strip(m) : m));
      });
      await tabbed.route(/\/api\/sessions$/, async (r) => {
        if (!hide || r.request().method() !== 'GET') return r.continue();
        const response = await r.fetch();
        await r.fulfill({ response, body: strip(await response.text()) });
      });
      await tabbed.route(new RegExp(`/api/sessions/${first}$`), async (r) => { if (hide) await gate; await r.continue().catch(() => {}); });
      await tabbed.goto(BASE); await tabbed.waitForSelector('select[aria-label=Workspace]');
      await tab(/Comms/, tabbed); await select(first, tabbed);
      hide = true;
      await tabbed.reload(); await tabbed.waitForSelector('select[aria-label=Workspace]');
      await row(two, tabbed).waitFor({ timeout: 30000 });
      await sleep(1500);
      const docks = await tabbed.locator('[data-dock]').count(), told = await tabbed.locator('[data-restoring]').count();
      await shot('r2-restoring', tabbed);
      hide = false; release();
      for (const ws of sockets.splice(0)) await ws.close().catch(() => {});
      await until('restored', async () => (await chosen(tabbed)) === first, 40000);
      check('R2 no other session stands in while the chosen one is read', docks === 0 && told === 1 && (await chosen(tabbed)) === first, `docks while restoring ${docks}, loading shown ${told}`);
      await tabbed.close();
    });

    await scenario('P1 processes left by an Executor that was replaced', async () => {
      const sid = await make('HOLD TOOL DETACH p1');
      await inState('running');
      await until('tool', async () => exists('tool.pid'), 20000);
      const tool = sh(`cat ${WS}/tool.pid`), ran = spawns();
      sh("pkill -9 -f '^/bin2/agent-hq-executor'; true");
      await inState('disconnected', page, 40000);
      execFileSync('docker', ['exec', '-d', C, 'bash', '/work/ex.sh']);
      await inState('unknown', page, 60000);
      await button('Detail & pemulihan').click();
      const stop = page.getByRole('button', { name: 'Hentikan proses sisa', exact: true });
      await stop.waitFor({ timeout: 60000 });
      check('P1 the leftovers are alive and the workspace is held until the user acts', alive(tool) && spawns() === ran, `pid ${tool}`);
      await shot('p1-leftovers');
      await stop.dblclick();
      await until('gone', async () => !alive(tool), 40000);
      await stop.waitFor({ state: 'detached', timeout: 40000 });
      const s = await get(sid);
      const acts = (await server(`/sessions/${sid}/continuity`)).audit.filter((a) => a.action === 'stop_leftovers');
      check('P1 ended once, recorded once, the outcome stays unknown, nothing was run again', acts.length === 1 && s.status === 'unknown' && spawns() === ran, `audit ${acts.length}, ${s.status}`);
      await shot('p1-stopped');
      await page.getByRole('button', { name: 'Detail sesi' }).first().click().catch(() => {});
    });

    await scenario('P2 a new execution from a checkpoint', async () => {
      // The Executor of P1 holds e07-ws with an unresolved attempt, so this runs in the other workspace.
      const w2 = await other();
      const dir = '/work/ws/e07-other';
      const made = await api('POST', '/sessions', { workspace_id: w2, prompt: 'Create base.txt containing exactly B.', client_request_id: id() });
      const sid = made.body.id;
      await over(sid, 1);
      sh(`rm ${dir}/.fake-oc-state.json`);
      await api('POST', `/sessions/${sid}/messages`, { prompt: 'Create two.txt containing exactly TWO.', client_request_id: id() });
      await over(sid, 2);
      await page.reload(); await ready(); await tab(/Comms/); await select(sid);
      await dock().getByRole('button', { name: /Info sesi|Detail & pemulihan/ }).first().click();
      const start = page.getByRole('button', { name: 'Mulai eksekusi baru dari checkpoint', exact: true });
      await start.waitFor({ timeout: 40000 });
      await shot('p2-offered');
      const ran = spawns(), had = (await sessions()).length;
      await start.dblclick();
      const fresh = await until('new session', async () => (await sessions()).length === had + 1 && (await sessions()).find((x) => x.attempts?.[0]?.prompt?.includes('base.txt') || x.id !== sid), 40000);
      await sleep(5000);
      const all = await sessions();
      check('P2 one new session with one execution', all.length === had + 1 && spawns() === ran + 1, `sessions +${all.length - had}, spawns +${spawns() - ran}, ${fresh.id}`);
    });

    await scenario('C the same facts and buttons in Office and in Comms', async () => {
      const w4 = await other();
      await page.reload(); await ready(); await tab(/Comms/);
      const made = await api('POST', '/sessions', { workspace_id: w4, prompt: 'DAEMON HOLD c', client_request_id: id() });
      const sid = made.body.id;
      await row(sid).waitFor({ timeout: 30000 }); await select(sid);
      await inState('running');
      const read = async () => ({
        state: await dock().getAttribute('data-state'),
        facts: await dock().locator('[data-fact]').allInnerTexts(),
        buttons: await dock().getByRole('button').allInnerTexts(),
      });
      const both = async (kind) => {
        await tab(/Comms/); await inState(kind, page, 60000);
        const comms = await read(), main = await page.locator('[data-conversation-pane]').innerText();
        await tab(/Office/);
        if (!(await dock().isVisible().catch(() => false))) {
          await page.locator(`[data-character="${sid}"]`).click({ force: true });
          await page.locator('[data-agent-card]').getByRole('button', { name: /Buka panel|Buka percakapan/ }).first().click().catch(() => {});
          if ((await page.locator('[data-conversation-pane]').count()) > 0) await tab(/Office/);
        }
        await inState(kind);
        const office = await read();
        check(`C ${kind}: Office and Comms show the same`, J(comms) === J(office), `${J(comms)} / ${J(office)}`);
        return main;
      };
      await both('running');
      const tool = await until('daemon', async () => sh('cat /work/ws/e07-other/tool.pid'), 20000);
      await tab(/Comms/); await button('Hentikan').click();
      const main = await both('stop_unverified');
      await tab(/Comms/); await axe('Comms with the Control Dock');
      await tab(/Office/); await axe('Office with the Control Dock', '[data-dock]');
      const said = main.split('belum terbukti').length - 1 + main.split('belum terverifikasi').length - 1;
      await shot('c-stop-unverified-office');
      await tab(/Comms/);
      await shot('c-stop-unverified-comms');
      check('C why a new instruction is blocked is said once', main.split('Instruksi baru diblokir').length === 2 && main.split('belum terbukti').length === 2 && (await box().count()) === 0, `"diblokir" ${main.split('Instruksi baru diblokir').length - 1}, "belum terbukti/terverifikasi" ${said}: ${main.replace(/\n/g, ' ').slice(-600)}`);
      sh(`kill -9 ${tool}; true`);
      await button('Ulangi penghentian').click();
      await both('cancelled');
    });

    // Last: the provider is held afterwards, for every session of this model.
    await scenario('Q a quota hold that reaches several sessions', async () => {
      await page.reload(); await ready();
      const w3 = await other();
      const session = async (prompt) => (await api('POST', '/sessions', { workspace_id: w3, prompt, client_request_id: id() })).body.id;
      const refused = await session('PFAIL:free-limit PMSG=private-of-owner q');
      await over(refused, 1);
      const one = await session('Create q1.txt containing exactly 1.');
      const two = await session('Create q2.txt containing exactly 2.');
      const ran = spawns();
      await tab(/Comms/); await select(one);
      const retry = button('Coba lagi');
      await retry.waitFor({ timeout: 40000 });
      const ask = page.locator('[data-quota-release]');
      const confirm = ask.getByRole('button', { name: 'Coba satu instruksi' });
      await retry.click();
      await ask.locator('[data-affected]').waitFor({ timeout: 20000 });
      const said = (await ask.innerText()).replace(/\n/g, ' ');
      check('Q1 the model, the scope and the number of sessions are told before anything is done', said.includes('fake') && said.includes('2 sesi') && said.includes('Satu instruksi') && said.includes('bersama akun lain') && said.includes('tetap'), said);
      await shot('q1-confirm');
      await axe('quota question', '[data-quota-release]');
      const focus = () => page.evaluate(() => Boolean(document.activeElement?.closest('[data-quota-release]')));
      let inside = await focus();
      for (let i = 0; i < 4; i++) { await page.keyboard.press('Tab'); inside = inside && (await page.evaluate(() => document.activeElement === document.body || Boolean(document.activeElement?.closest('[data-quota-release]')))); }
      await page.keyboard.press('Escape');
      await sleep(500);
      check('Q1 keyboard: the focus stays in the question and Escape refuses it', inside && (await ask.count()) === 0 && spawns() === ran);
      await retry.click(); await ask.locator('[data-affected]').waitFor();
      await ask.getByRole('button', { name: 'Batal' }).click();
      await sleep(1500);
      check('Q2 cancelled: nothing runs', spawns() === ran && (await ask.count()) === 0);
      // The number changes while the question is open.
      await retry.click(); await ask.locator('[data-affected]').waitFor();
      await api('POST', `/sessions/${two}/cancel`, {});
      await confirm.click();
      await ask.getByRole('alert').waitFor({ timeout: 20000 });
      await until('new number', async () => (await ask.locator('[data-affected]').innerText()).startsWith('1 sesi'), 20000);
      check('Q3 a number that is no longer true lifts nothing and is read again', spawns() === ran);
      await ask.getByRole('button', { name: 'Batal' }).click();
      // Another account waits for the same model.
      sh(`echo "CREATE user_account SET principal='second', password_hash=(SELECT VALUE password_hash FROM user_account WHERE principal='owner')[0], created_ms=1;" | /bin2/surreal sql --endpoint http://127.0.0.1:18002 -u root -p r4-synthetic --ns r4 --db r4`);
      const second = await ui.browser.newContext();
      const p = await second.newPage();
      await p.goto(BASE);
      await p.fill('input[autocomplete=username]', 'second');
      await p.fill('input[type=password]', 'r4-synthetic-owner-pass');
      await p.click('button[type=submit]');
      await p.waitForSelector('select[aria-label=Workspace]');
      const theirs = await p.evaluate(async (rid) => {
        const send = async (path, body) => (await fetch('/api' + path, { method: 'POST', credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: JSON.stringify(body) })).json();
        const ws = await send('/workspaces', { name: 'e07-other' });
        return send('/sessions', { workspace_id: ws.id, prompt: 'Create theirs.txt containing exactly 3.', client_request_id: rid });
      }, id());
      await retry.click(); await ask.locator('[data-affected]').waitFor({ timeout: 20000 });
      const own = (await ask.innerText()).replace(/\n/g, ' ');
      check('Q4 another account waits too: the question counts only your own and names nobody', own.includes('1 sesi Anda') && !own.includes('second') && !own.includes('theirs') && spawns() === ran && Boolean(theirs.id), own);
      await shot('q4-shared');
      await confirm.click();
      await over(one, 1);
      await until('theirs runs', async () => sh('test -e /work/ws/e07-other/theirs.txt && echo y || echo n') === 'y', 40000);
      await sleep(2000);
      // E05 batch 4.0: nothing the provider told the owner is in the other account's screen or API.
      const mineSays = JSON.stringify(await server(`/sessions/${refused}/continuity`));
      await p.getByRole('tab', { name: /Comms/ }).first().click();
      await p.locator(`[data-session-row="${theirs.id}"]`).click();
      await p.getByRole('button', { name: /Info sesi|Detail & pemulihan|Detail/ }).first().click();
      await sleep(2500);
      const theirScreen = await p.locator('body').innerText();
      const theirApi = await p.evaluate(async (sid) => (await Promise.all(['/sessions', `/sessions/${sid}`, `/sessions/${sid}/continuity`, '/attention', '/resources'].map(async (u) => (await fetch('/api' + u, { credentials: 'include' })).text()))).join(' '), theirs.id);
      await p.screenshot({ path: `${OUT}/q6-other-account.png` });
      check('Q6 the other account is told nothing of yours', mineSays.includes('private-of-owner') && !theirScreen.includes('private-of-owner') && !theirApi.includes('private-of-owner') && !theirScreen.includes(refused) && !theirApi.includes(refused));
      await second.close();
      check('Q5 one trial of yours is answered: both waiting instructions run once; the refused one is not run again', spawns() === ran + 2 && sh('cat /work/ws/e07-other/q1.txt') === '1' && (await get(refused)).attempts.length === 1, `spawns +${spawns() - ran}`);
    });
  } finally {
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
    console.log(`TOTAL ${count} checks, ${bad} not ok`);
    await ui.browser.close();
  }
  process.exit(bad ? 1 : 0);
})().catch((e) => { console.error(e); process.exit(1); });
