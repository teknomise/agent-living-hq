// E05 batch 4.3: Stop and Reject on old data, and two permission cards one after the other. Real Chrome
// -> built UI -> Control Plane -> Executor, deterministic runtime. What was sent is counted in the
// browser and on the server.
// usage: SP=<scratch> ../../e05-batch-03-3/tests/run.sh fake ../../e05-batch-04-3/tests/guard.cjs
const { open, sh, sleep } = require('../../e05-batch-02-1/tests/common.cjs');
const OUT = process.env.SHOTS;
const J = JSON.stringify;
const WS = '/work/ws/e07-ws';
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const replies = () => Number(sh(`grep -c "^reply " ${WS}/.fake-oc.log || true`));

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, until, ready, context } = ui;
  // The stream of the page can be cut while the server stays reachable, or everything can.
  let down = false, cut = false;
  const sockets = [];
  await context.routeWebSocket(/\/api\/ws\/workspace/, (ws) => {
    if (down) return ws.close();
    ws.connectToServer();
    sockets.push(ws);
  });
  const sent = [];
  context.on('request', (r) => { if (r.method() === 'POST' && /\/api\/(sessions|attention)\/.*(cancel|reply|respond|messages)/.test(r.url())) sent.push(new URL(r.url()).pathname.replace('/api', '')); });
  await page.route(/\/api\/(sessions|attention)/, (route) => (cut ? route.abort() : route.continue()));

  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const status = (sid, want) => until(`status ${want}`, async () => { const s = await get(sid); return s.status === want ? s : null; }, 60000, 200);
  const panel = (sid) => page.locator(`[data-panel-session="${sid}"]`);
  const button = (sid, name) => panel(sid).getByRole('button', { name, exact: true });
  const old = async (yes) => {
    down = yes;
    if (yes) for (const s of sockets.splice(0)) await s.close().catch(() => {});
    await until(yes ? 'old' : 'fresh', async () => ((await page.locator('[data-panel-connection="Terputus"]').count()) > 0) === yes, 60000);
  };
  let w, n = 0;
  const make = async (prompt) => (await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: `e0543-grd-${String(++n).padStart(4, '0')}` })).body.id;
  const show = async (ids) => {
    await page.evaluate((v) => localStorage.setItem('ahq.multi.v1.owner', v), J({ mode: 'split', slots: [...ids, null, null].slice(0, 4), active: 0, ratio: 0.5 }));
    await page.reload(); await ready();
    await page.getByRole('tab', { name: /Multi/ }).first().click();
    await page.waitForSelector('[data-multi]');
    for (const id of ids) await panel(id).locator('[data-conversation], [data-panel-brief]').waitFor({ timeout: 30000 });
  };
  const scenario = async (name, fn) => {
    console.log(`--- ${name}`);
    try { await fn(); } catch (e) {
      check(`${name}: finished`, false, String(e).split('\n').slice(0, 3).join(' | ').slice(0, 400));
      await page.screenshot({ path: `${OUT}/guard-fail-${name.split(' ')[0]}.png` }).catch(() => {});
    }
    cut = false; down = false;
    const listed = (await api('GET', '/sessions')).body?.sessions ?? [];
    for (const x of listed.filter((x) => !['completed', 'failed', 'cancelled'].includes(x.status))) await api('POST', `/sessions/${x.id}/cancel`, {}).catch(() => {});
  };

  try {
    await ui.signIn();
    w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await page.reload(); await ready();
    await page.selectOption('select[aria-label=Workspace]', w);

    await scenario('G1 stop on old data', async () => {
      const a = await make('HOLD payload-g1');
      await status(a, 'running');
      await show([a]);
      await button(a, 'Hentikan').waitFor({ timeout: 30000 });
      await old(true);
      cut = true;
      let since = sent.length;
      await button(a, 'Hentikan').click();
      await sleep(1500);
      check('G1 the server cannot be asked: nothing is sent, and it is said', sent.length === since && /tidak dikirim/.test(await panel(a).innerText()), J(sent.slice(since)));
      cut = false;
      check('G1 and the agent still runs', (await get(a)).status === 'running');
      since = sent.length;
      await button(a, 'Hentikan').click();
      await status(a, 'cancelled');
      check('G1 the server answers again while the stream is still down: one stop', J(sent.slice(since)) === J([`/sessions/${a}/cancel`]), J(sent.slice(since)));
    });

    await scenario('G2 refuse on old data', async () => {
      const a = await make('ASK Create tolak.txt containing exactly TOLAK.');
      await status(a, 'running');
      await show([a]);
      await button(a, 'Tolak').waitFor({ timeout: 30000 });
      const b = await make('answer payload-antre');
      await status(b, 'queued');
      await show([a, b]);
      await button(a, 'Tolak').waitFor({ timeout: 30000 });
      await old(true);
      check('G2 old data: allowing is not offered or is disabled', (await button(a, 'Izinkan sekali').count()) === 0 || (await button(a, 'Izinkan sekali').isDisabled()));
      await panel(b).locator('header h3').click();
      check('G2 old data: the queue cannot be left', await button(b, 'Batalkan antrean').isDisabled());
      check('G2 old data: no instruction can be written', (await panel(b).getByRole('textbox', { name: 'Instruksi' }).count()) === 0 || (await panel(b).getByRole('textbox', { name: 'Instruksi' }).isDisabled()));
      check('G2 old data: checking again and reading stay', (await panel(a).locator('[data-conversation]').innerText()).includes('tolak.txt'));
      cut = true;
      const before = replies();
      let since = sent.length;
      await button(a, 'Tolak').click();
      await sleep(1500);
      check('G2 the server cannot be asked: nothing is sent', sent.length === since && replies() === before, J(sent.slice(since)));
      cut = false;
      since = sent.length;
      await button(a, 'Tolak').click();
      await until('refused', async () => replies() === before + 1, 30000);
      check('G2 asked first, then one refusal to that request', sent.slice(since).length === 1 && sent[since].startsWith(`/sessions/${a}/permissions/`), J(sent.slice(since)));
    });

    await scenario('G3 refuse from Needs you on old data', async () => {
      const a = await make('ASK Create daftar.txt containing exactly DAFTAR.');
      await status(a, 'running');
      await show([a]);
      await button(a, 'Tolak').waitFor({ timeout: 30000 });
      await old(true);
      cut = true;
      const before = replies();
      const since = sent.length;
      await page.locator('[aria-label^="Needs you "]').first().click();
      await page.locator('[data-attention-id]').getByRole('button', { name: 'Tolak' }).first().click();
      await sleep(1500);
      check('G3 the list sends nothing either', sent.length === since && replies() === before, J(sent.slice(since)));
      await page.keyboard.press('Escape');
    });

    await scenario('G4 a double click on the first of two cards', async () => {
      const a = await make('ASK PAIR Create pasangan.txt containing exactly PASANG.');
      await until('two asked', async () => (await get(a)).pending_permissions?.length === 2, 60000);
      await show([a]);
      await until('two cards', async () => (await panel(a).locator('[data-request-id]').count()) === 2, 30000);
      await sleep(1500);
      const [first, second] = await panel(a).locator('[data-request-id]').evaluateAll((els) => els.map((e) => e.dataset.requestId));
      const spot = await panel(a).locator(`[data-request-id="${first}"]`).getByRole('button', { name: 'Tolak' }).boundingBox();
      const x = spot.x + spot.width / 2, y = spot.y + spot.height / 2;
      const before = replies();
      const since = sent.length;
      await page.mouse.dblclick(x, y);
      await until('one answered', async () => (await panel(a).locator('[data-request-id]').count()) === 1, 30000);
      await page.screenshot({ path: `${OUT}/guard-two-cards.png` });
      await sleep(2000); // well past the short pause
      await page.mouse.click(x, y);
      await sleep(1500);
      check('G4 one decision only, for the card that was clicked', sent.slice(since).length === 1 && sent[since].includes(first) && replies() === before + 1, J(sent.slice(since)));
      check('G4 the other request still asks, its card did not take the place', (await panel(a).locator(`[data-request-id="${second}"]`).count()) === 1 && (await panel(a).locator(`[data-request-done="${first}"]`).count()) === 1);
      await panel(a).locator(`[data-request-id="${second}"]`).getByRole('button', { name: 'Tolak' }).click();
      await until('both', async () => replies() === before + 2, 30000);
      check('G4 the second is answered by its own card', sent.slice(since)[1].includes(second));
    });

    await scenario('G5 stop after a swap', async () => {
      const a = await make('HOLD payload-g5');
      await status(a, 'running');
      const b = await make('answer payload-g5b');
      await status(b, 'queued');
      await show([a, b]);
      await panel(a).getByRole('button', { name: 'Pilihan panel' }).click();
      await page.getByRole('button', { name: /^Tukar dengan/ }).first().click();
      await sleep(600);
      const since = sent.length;
      await button(a, 'Hentikan').click();
      await status(a, 'cancelled');
      check('G5 the stop follows the session, not the place', J(sent.slice(since)) === J([`/sessions/${a}/cancel`]), J(sent.slice(since)));
    });

    await scenario('G6 another account on the same browser', async () => {
      const a = await make('HOLD payload-rahasia-akun-satu');
      await status(a, 'running');
      await show([a]);
      await page.getByRole('button', { name: 'Logout' }).click();
      await page.waitForSelector('input[type=password]', { timeout: 30000 });
      const store = await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]));
      const since = sent.length;
      await sleep(12000); // longer than every timer of the page
      check('G6 nothing of the account stays on the screen or is sent after logout', !(await page.content()).includes('payload-rahasia-akun-satu') && sent.length === since && !store.includes('payload-rahasia-akun-satu'), store.slice(0, 200));
    });
    await ui.signIn();
    await page.selectOption('select[aria-label=Workspace]', w);
    // What G6 left running could not be stopped while nobody was signed in.
    for (const x of (await api('GET', '/sessions')).body.sessions.filter((x) => !['completed', 'failed', 'cancelled'].includes(x.status))) await api('POST', `/sessions/${x.id}/cancel`, {});

    await scenario('G7 the second click of a double click, whatever lies under it', async () => {
      const a = await make('ASK Create ketuk.txt containing exactly KETUK.');
      await status(a, 'running');
      await show([a]);
      await button(a, 'Tolak').waitFor({ timeout: 30000 });
      await sleep(1500);
      const spot = await button(a, 'Tolak').boundingBox();
      const before = replies();
      const since = sent.length;
      // As when the card under the pointer changed between the two clicks: only the second one arrives here.
      await page.mouse.move(spot.x + spot.width / 2, spot.y + spot.height / 2);
      await page.mouse.down({ clickCount: 2 });
      await page.mouse.up({ clickCount: 2 });
      await sleep(1500);
      check('G7 a second click decides nothing', sent.length === since && replies() === before, J(sent.slice(since)));
      await button(a, 'Tolak').click();
      await until('refused', async () => replies() === before + 1, 30000);
      check('G7 a single click does', sent.length === since + 1);
    });

    await scenario('G8 the server is gone: asking does not pile up', async () => {
      const a = await make('HOLD payload-g8');
      await status(a, 'running');
      await show([a]);
      await button(a, 'Hentikan').waitFor({ timeout: 30000 });
      let asked = 0;
      const count_ = (r) => { if (r.url().includes(`/api/sessions/${a}`)) asked++; };
      context.on('request', count_);
      cut = true;
      await sleep(45000);
      context.off('request', count_);
      check('G8 at most about one read in three seconds during the outage', asked >= 1 && asked <= 20, `${asked} in 45 s`);
    });

    await scenario('G9 a late refusal does not release the form that came after', async () => {
      const a = await make('answer payload-g9');
      await until('over', async () => (await get(a)).status === 'completed', 60000);
      await show([a]);
      await page.getByRole('tab', { name: /Comms/ }).first().click();
      let n_ = 0;
      const posted = /\/api\/sessions$/;
      await page.route(posted, async (route) => {
        if (route.request().method() !== 'POST') return route.fallback();
        if (++n_ === 1) {
          await sleep(3000);
          return route.fulfill({ status: 400, contentType: 'application/json', body: J({ error: 'ditolak untuk uji', error_code: 'INVALID_REQUEST' }) });
        }
        const response = await route.fetch();
        await sleep(6000);
        await route.fulfill({ response }).catch(() => {});
      });
      const form = () => page.getByRole('form', { name: 'Sesi baru' });
      const words = () => page.getByRole('textbox', { name: 'Instruksi pekerjaan' });
      const open_ = () => page.getByRole('button', { name: 'Sesi baru' }).first().click();
      const total = async () => (await api('GET', '/sessions')).body.sessions.length;
      const had = await total();
      await open_(); await words().fill('answer payload-pertama');
      await form().locator('button[type=submit]').click();
      await form().getByRole('button', { name: 'Batal' }).click();
      await open_(); await words().fill('answer payload-kedua');
      await form().locator('button[type=submit]').click();
      await sleep(10000);
      await page.unroute(posted);
      check('G9 the second session is made once and its form is closed', (await total()) === had + 1 && (await form().count()) === 0, `${(await total()) - had} made, form ${await form().count()}`);
    });
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
  } catch (e) {
    check('script', false, String(e).slice(0, 900));
  }
  await ui.browser.close();
  console.log(`TOTAL ${count} checks, ${bad} not ok`);
  process.exit(bad ? 1 : 0);
})();
