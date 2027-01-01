// E05 Batch 5.1: two accounts, two tabs of one browser, one account that gets revoked. Real Chrome ->
// built UI -> Control Plane -> Executor, deterministic runtime, real SurrealDB.
// usage: SP=<scratch> [DIST=<built UI>] ../../e05-batch-03-3/tests/run.sh fake ../../e05-batch-05-1/tests/session.cjs
const { chromium } = require('playwright-core');
const { execFileSync, spawnSync } = require('child_process');
const C = process.env.AHQ_C, OUT = process.env.SHOTS, URL = 'http://127.0.0.1:3919/';
const sh = (cmd) => execFileSync('docker', ['exec', C, 'sh', '-c', cmd], { encoding: 'utf8' }).trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
let bad = 0, count = 0;
const check = (n, ok, d = '') => { count++; if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };

const OWNER = ['owner', 'r4-synthetic-owner-pass'], EVE = ['eve', 'eve-synthetic-pass-1'];
const OWNER_MARK = 'RAHASIA-OWNER', EVE_MARK = 'MILIK-EVE', DRAFT = 'DRAF-RAHASIA-OWNER';

function sql(q) {
  const r = spawnSync('docker', ['exec', '-i', C, '/bin2/surreal', 'sql', '-e', 'ws://127.0.0.1:18002', '-u', 'root', '-p', 'r4-synthetic', '--ns', 'r4', '--db', 'r4', '--json', '--hide-welcome'], { input: q + '\n', encoding: 'utf8' });
  if (r.status !== 0) throw new Error('sql ' + r.stderr);
  return r.stdout.trim() ? JSON.parse(r.stdout.trim().split('\n').pop()) : null;
}
const ok200 = async () => { for (let i = 0; i < 100; i++) { try { if ((await fetch(URL + 'api/healthz')).ok) return; } catch { /* not yet */ } await sleep(200); } throw new Error('server did not come back'); };
const restart = async (script) => {
  sh('pkill -f "^/bin2/agent-hq-server" || true');
  await sleep(700);
  execFileSync('docker', ['exec', '-d', C, 'bash', script]);
  await ok200();
};
/** A second account with a password: the server only makes one when there is none. */
async function secondAccount() {
  const owner = sql('SELECT principal, password_hash, created_ms FROM user_account;')[0][0];
  sh(`sed 's/OWNER_PASSWORD=r4-synthetic-owner-pass/OWNER_PASSWORD=${EVE[1]}/; s/OWNER_PRINCIPAL=owner/OWNER_PRINCIPAL=eve/' /work/cp.sh > /work/cp-eve.sh`);
  sql('DELETE user_account;');
  await restart('/work/cp-eve.sh');
  await sleep(1500);
  sql(`CREATE user_account SET principal='owner', password_hash='${owner.password_hash}', created_ms=${owner.created_ms};`);
  await restart('/work/cp.sh');
}

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const errors = [];
  const watch = (page) => {
    page.sockets = [];
    page.frames_ = [];
    page.on('pageerror', (e) => errors.push(String(e)));
    page.on('websocket', (ws) => {
      page.sockets.push(ws);
      ws.on('framereceived', (f) => page.frames_.push({ at: Date.now(), text: String(f.payload) }));
    });
    return page;
  };
  const newContext = () => browser.newContext({ viewport: { width: 1440, height: 900 } });
  const context = await newContext();
  // What the browser itself holds: every socket the page made, with its state.
  await context.addInitScript(() => {
    const Real = window.WebSocket;
    window.__ws = [];
    window.WebSocket = class extends Real {
      constructor(url, protocols) { super(url, protocols); window.__ws.push(this); }
    };
  });
  const A = watch(await context.newPage());
  const api = (page, m, p, body, extra = {}) => page.evaluate(async ([m, p, body, extra]) => {
    try {
      const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1', ...extra }, body: body ? JSON.stringify(body) : undefined });
      let parsed = null;
      try { parsed = await r.json(); } catch { /* none */ }
      return { status: r.status, body: parsed };
    } catch { return { status: 0, body: null }; }
  }, [m, p, body, extra]);
  const until = async (what, fn, ms = 12000) => {
    for (const t0 = Date.now(); Date.now() - t0 < ms;) {
      const v = await fn().catch(() => null);
      if (v) return v;
      await sleep(200);
    }
    return null;
  };
  const gate = (page) => page.locator('input[autocomplete=username]');
  const app = (page) => page.locator('select[aria-label=Workspace]');
  const atGate = (page, ms) => until('gate', async () => (await gate(page).count()) === 1, ms);
  const atApp = (page, ms) => until('app', async () => (await app(page).count()) === 1, ms);
  const signIn = async (page, [user, password]) => {
    if (!page.url().startsWith(URL)) await page.goto(URL);
    await gate(page).waitFor({ timeout: 15000 });
    await page.fill('input[autocomplete=username]', user);
    await page.fill('input[type=password]', password);
    await page.click('button[type=submit]');
    await app(page).waitFor({ timeout: 20000 });
  };
  /** Everything a person could read on the page, what is typed into it included. */
  const seen = (page) => page.evaluate(() => document.body.innerText + [...document.querySelectorAll('input,textarea')].map((e) => e.value).join(' '));
  const stored = (page) => page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]));
  // Sockets the browser still holds (0 connecting, 1 open, 2 closing).
  const live = (page) => page.evaluate(() => window.__ws.filter((s) => s.readyState < 2).map((s) => s.url.replace(/^.*\/api/, '')));
  const open = async (page) => (await live(page)).length;
  const notice = (page) => page.getByTestId('logout-unconfirmed');
  const noticeText = async (page) => ((await notice(page).count()) ? (await notice(page).innerText()) : '');
  const out = async (page) => { await page.getByRole('button', { name: 'Logout' }).click(); };
  const shot = (page, name) => page.screenshot({ path: `${OUT}/${name}.png` });
  const me = (page) => api(page, 'GET', '/me');
  const clean = async () => {
    // Every scenario starts signed out with nothing left over.
    sql('REMOVE EVENT IF EXISTS boom ON auth_session;');
    await context.setOffline(false);
    await context.unrouteAll({ behavior: 'ignoreErrors' });
    await context.clearCookies();
    for (const p of context.pages()) if (p !== A) await p.close();
    await A.goto(URL);
    await A.evaluate(() => { localStorage.clear(); sessionStorage.clear(); });
    await A.goto(URL);
    A.sockets = [];
    A.frames_ = [];
  };
  const scenario = async (name, fn) => {
    console.log(`--- ${name}`);
    try { await clean(); await fn(); } catch (e) { check(`${name}: ran to its end`, false, String(e).split('\n')[0].slice(0, 200)); }
  };

  let running = '', theirs = '', ended = '';
  try {
    await A.goto(URL);
    await secondAccount();
    // Each account has a workspace and a session of its own.
    await signIn(A, OWNER);
    const w = (await api(A, 'POST', '/workspaces', { name: 'e07-ws' })).body.id;
    await api(A, 'PUT', '/me/workspace', { workspace_id: w });
    // One that is over (its composer takes words), then one that keeps running.
    ended = (await api(A, 'POST', '/sessions', { workspace_id: w, prompt: 'answer payload-SELESAI', client_request_id: 'e0551-owner-0002' })).body.id;
    await until('ended', async () => (await api(A, 'GET', `/sessions/${ended}`)).body.status === 'completed', 40000);
    running = (await api(A, 'POST', '/sessions', { workspace_id: w, prompt: `HOLD ${OWNER_MARK}`, client_request_id: 'e0551-owner-0001' })).body.id;
    const setup = await newContext();
    const E = await setup.newPage();
    await signIn(E, EVE);
    const w2 = (await api(E, 'POST', '/workspaces', { name: 'e07-other' })).body.id;
    await api(E, 'PUT', '/me/workspace', { workspace_id: w2 });
    theirs = (await api(E, 'POST', '/sessions', { workspace_id: w2, prompt: `answer ${EVE_MARK}`, client_request_id: 'e0551-eve-0001' })).body.id;
    await setup.close();
    check('setup: two accounts, each with a session of its own', Boolean(running && theirs), `${running} ${theirs}`);

    const typeDraft = async (page) => {
      await page.evaluate((id) => sessionStorage.setItem('ahq.ui.v1', JSON.stringify({ tab: 'communication', sessionId: id })), ended);
      await page.reload();
      await atApp(page);
      await page.getByRole('textbox', { name: 'Instruksi', exact: true }).first().fill(DRAFT, { timeout: 10000 });
      await sleep(300);
    };
    const showOwner = async (page) => {
      await page.evaluate((v) => localStorage.setItem('ahq.multi.v1.owner', v), J({ mode: 'split', slots: [running, null, null, null], active: 0, ratio: 0.5 }));
      await page.reload();
      await atApp(page);
      await page.getByRole('tab', { name: /Multi/ }).first().click();
      await until('owner panel', async () => (await seen(page)).includes(OWNER_MARK));
    };

    await scenario('T02 logout without a valid CSRF', async () => {
      await signIn(A, OWNER);
      const r = await A.evaluate(async () => (await fetch('/api/auth/logout', { method: 'POST', credentials: 'include' })).status);
      check('T02 a logout without the CSRF header is refused', r === 403, `HTTP ${r}`);
      check('T02 and the login stays', (await me(A)).status === 200);
    });

    await scenario('T01 T05 T08 T09 T13 logout with two tabs', async () => {
      await signIn(A, OWNER);
      await typeDraft(A);
      const B = watch(await context.newPage());
      await B.goto(URL);
      await atApp(B);
      await showOwner(B);
      await until('sockets', async () => (await open(A)) > 0 && (await open(B)) > 0);
      check('before: both tabs show the account and hold streams', (await seen(A)).includes(DRAFT) && (await seen(B)).includes(OWNER_MARK) && (await open(A)) > 0 && (await open(B)) > 0, `sockets ${await open(A)}/${await open(B)}`);
      await shot(A, '01-tab-a-before');
      await shot(B, '02-tab-b-before');
      await out(A);
      check('T01 the tab that signs out shows the login', Boolean(await atGate(A, 5000)));
      check('T05 the other tab leaves the account too', Boolean(await atGate(B, 5000)));
      await until('confirmed', async () => (await notice(A).count()) === 0 && (await me(A)).status === 401);
      check('T01 the server ended the login', (await me(A)).status === 401 && (await context.cookies()).length === 0);
      const [a, b] = [await seen(A), await seen(B)];
      check('T01 T05 nothing of the account stays on either screen', ![a, b].some((t) => t.includes(OWNER_MARK) || t.includes(DRAFT)));
      await until('closed', async () => (await open(A)) === 0 && (await open(B)) === 0, 5000);
      check('T08 T09 every socket of both tabs is closed', (await open(A)) === 0 && (await open(B)) === 0, `open ${await open(A)}/${await open(B)}`);
      const kept = (await stored(A)) + (await stored(B));
      check('T01 T13 no draft, no pending mark, nothing of the session in storage', !kept.includes(DRAFT) && !kept.includes('logout-pending') && !kept.includes(OWNER_MARK), kept.slice(0, 200));
      await shot(A, '03-tab-a-after');
      await shot(B, '04-tab-b-after');
    });

    await scenario('T15 T16 the work goes on and comes back', async () => {
      await signIn(A, OWNER);
      await showOwner(A);
      const s = (await api(A, 'GET', `/sessions/${running}`)).body;
      check('T15 the session still runs after the logout', s.status === 'running' && s.attempts.length === 1, `${s.status}, attempts ${s.attempts.length}`);
      check('T15 it still holds its workspace', s.workspace_reservation?.state === 'held');
      check('T16 after signing in again it is shown', (await seen(A)).includes(OWNER_MARK));
    });

    await scenario('T03 the database cannot store the logout', async () => {
      await signIn(A, OWNER);
      await showOwner(A);
      const token = (await context.cookies()).find((c) => c.name === 'ahq_session').value;
      sql("DEFINE EVENT boom ON auth_session WHEN true THEN { THROW 'injected' };");
      await out(A);
      await atGate(A, 5000);
      await until('notice', async () => (await noticeText(A)).includes('belum terkonfirmasi'), 8000);
      check('T03 the page says the logout is not confirmed, and offers to repeat it', (await noticeText(A)).includes('belum terkonfirmasi') && (await A.getByRole('button', { name: 'Coba keluar lagi' }).count()) === 1, (await noticeText(A)).slice(0, 90));
      check('T03 nothing of the account is on the screen', !(await seen(A)).includes(OWNER_MARK) && (await open(A)) === 0, `open ${await open(A)}`);
      check('T03 the browser stores no token', !(await stored(A)).includes(token));
      await shot(A, '05-logout-unconfirmed');
      await A.reload();
      await sleep(2500);
      check('T03 a reload does not sign in again', (await gate(A).count()) === 1 && (await app(A).count()) === 0);
      const r = await me(A);
      check('T03 the server refuses the login meanwhile', r.status === 401, `${r.status} ${r.body?.error_code}`);
      sql('REMOVE EVENT boom ON auth_session;');
      await A.getByRole('button', { name: 'Coba keluar lagi' }).click();
      await until('gone', async () => (await notice(A).count()) === 0, 8000);
      check('T03 the repeat finishes it', (await notice(A).count()) === 0 && (await context.cookies()).length === 0 && (await gate(A).count()) === 1);
      await shot(A, '06-logout-confirmed-after-retry');
    });

    await scenario('T04 the connection is lost', async () => {
      await signIn(A, OWNER);
      await showOwner(A);
      await context.setOffline(true);
      await out(A);
      await until('notice', async () => (await noticeText(A)).includes('belum terkonfirmasi'), 8000);
      check('T04 without a connection the page says it is not confirmed', (await noticeText(A)).includes('belum terkonfirmasi'));
      check('T04 and shows nothing of the account', (await gate(A).count()) === 1 && !(await seen(A)).includes(OWNER_MARK));
      await shot(A, '07-logout-offline');
      await context.setOffline(false);
      await A.reload();
      await until('done', async () => (await gate(A).count()) === 1 && (await notice(A).count()) === 0, 10000);
      check('T04 back online, the next load finishes the logout by itself', (await notice(A).count()) === 0 && (await context.cookies()).length === 0);
    });

    await scenario('T06 T07 T17 another account, Multi-Agent open, a late answer', async () => {
      await signIn(A, OWNER);
      await showOwner(A);
      let held = null, release;
      const freed = new Promise((r) => (release = r));
      await A.route(`**/api/sessions/${running}`, async (route) => {
        const response = await route.fetch();
        held = (await response.text()).includes(OWNER_MARK);
        await freed;
        await route.fulfill({ response }).catch(() => {});
      });
      await until('a late answer', async () => held !== null, 15000);
      const B = watch(await context.newPage());
      await B.goto(URL);
      await atApp(B);
      await out(B);
      await atGate(A, 5000);
      await signIn(B, EVE);
      await atApp(A, 10000);
      await A.getByRole('tab', { name: /Comm/ }).first().click();
      const switched = await until('tab A is eve', async () => (await seen(A)).includes(EVE_MARK), 10000);
      release();
      await sleep(2000);
      const text = await seen(A);
      check('T06 T17 the old tab shows the new account', Boolean(switched));
      check('T07 an answer of the earlier account that arrives late is not shown', held === true && !text.includes(OWNER_MARK), `held ${held}`);
      check('T17 nothing of the earlier account in Multi', !text.includes(OWNER_MARK) && !(await stored(A)).includes(DRAFT));
      const multi = await A.evaluate(() => [localStorage.getItem('ahq.multi.v1.owner'), localStorage.getItem('ahq.multi.v1.eve')]);
      check('T13 each account keeps its own layout', (multi[0] ?? '').includes(running) && !(multi[1] ?? '').includes(running), J(multi).slice(0, 160));
      await shot(A, '08-tab-a-now-eve');
    });

    await scenario('T14 another login that no tab was told about', async () => {
      await signIn(A, OWNER);
      await showOwner(A);
      const B = watch(await context.newPage());
      await B.goto(URL + 'api/healthz');
      const t0 = Date.now();
      const login = await api(B, 'POST', '/auth/login', { principal: EVE[0], password: EVE[1] });
      check('the cookie is eve\'s now', login.status === 200, `HTTP ${login.status}`);
      const old = await api(B, 'POST', `/sessions/${running}/cancel`, {}, { 'x-ahq-principal': 'owner' });
      check('T14 a command of the old page is refused', old.status === 409 && old.body?.error_code === 'IDENTITY_CHANGED', `${old.status} ${old.body?.error_code}`);
      const left = await until('left', async () => !(await seen(A)).includes(OWNER_MARK), 15000);
      check('T14 the old tab notices by the server and drops the account', Boolean(left), `${Date.now() - t0} ms`);
      await sleep(2000);
      const after = await seen(A);
      check('T14 and never mixes the two', !after.includes(OWNER_MARK) && A.frames_.filter((f) => f.at > t0 + 1000 && f.text.includes(OWNER_MARK)).length === 0);
    });

    await scenario('T10 the login runs out', async () => {
      await signIn(A, OWNER);
      await showOwner(A);
      sql(`UPDATE auth_session SET expires_ms=${Date.now() + 2000} WHERE principal='owner' AND revoked=false;`);
      const t0 = Date.now();
      const left = await atGate(A, 20000);
      check('T10 an expired login ends the view and its streams', Boolean(left) && (await open(A)) === 0, `${Date.now() - t0} ms, open ${await open(A)}`);
      check('T10 nothing of it stays', !(await seen(A)).includes(OWNER_MARK));
    });

    await scenario('R-F1 the answer of a logout arrives after the next login', async () => {
      await signIn(A, OWNER);
      let release;
      const freed = new Promise((r) => (release = r));
      await context.route('**/api/auth/logout', async (route) => {
        const response = await route.fetch();
        await freed;
        await route.fulfill({ response }).catch(() => {});
      });
      await out(A);
      await atGate(A, 5000);
      const B = watch(await context.newPage());
      await B.goto(URL);
      const login = signIn(B, OWNER).then(() => true, () => false);
      await sleep(2500);
      release();
      await login;
      await sleep(2500);
      const r = await me(B);
      check('R-F1 the new login survives the late answer', r.status === 200 && (await app(B).count()) === 1 && (await context.cookies()).length === 1, `HTTP ${r.status}`);
    });

    await scenario('R-F3 a login ran out, another account signs in on the same tab', async () => {
      await signIn(A, OWNER);
      await typeDraft(A);
      await sleep(500);
      sql(`UPDATE auth_session SET expires_ms=${Date.now() + 1000} WHERE principal='owner' AND revoked=false;`);
      await atGate(A, 20000);
      await signIn(A, EVE);
      await sleep(1500);
      await A.getByRole('tab', { name: /Comm/ }).first().click();
      await sleep(1000);
      check('R-F3 no draft of the earlier account in the tab', !(await stored(A)).includes(DRAFT) && !(await seen(A)).includes(DRAFT) && !(await seen(A)).includes(OWNER_MARK));
    });

    await scenario('T11 T18 the account is revoked while open', async () => {
      await signIn(A, EVE);
      await A.getByRole('tab', { name: /Comm/ }).first().click();
      const shown = await until('eve session', async () => (await seen(A)).includes(EVE_MARK));
      check('before: eve sees her own session', Boolean(shown) && (await open(A)) > 0);
      const admin = await newContext();
      const O = await admin.newPage();
      await signIn(O, OWNER);
      const r = await api(O, 'POST', '/admin/revoke', { principal: 'eve' });
      const t0 = Date.now();
      check('the owner revoked eve', r.status === 200, `HTTP ${r.status}`);
      const left = await atGate(A, 15000);
      check('T11 the open application leaves the account', Boolean(left), `${Date.now() - t0} ms`);
      await sleep(2000);
      const late = A.frames_.filter((f) => f.at > t0 && !/"kind":"(ping|revoked)"/.test(f.text));
      check('T18 no private frame arrives after the revocation took effect', late.length === 0, `${late.length}: ${late[0]?.text.slice(0, 100) ?? ''}`);
      check('T11 nothing of eve stays and her sockets are closed', !(await seen(A)).includes(EVE_MARK) && (await open(A)) === 0, `open ${await open(A)}`);
      await shot(A, '09-revoked');
      await admin.close();
    });

    check('no uncaught error in any page', errors.length === 0, errors.slice(0, 3).join(' | '));
  } catch (e) {
    check('the script ran to its end', false, String(e).split('\n')[0]);
  } finally {
    console.log(`${count - bad}/${count} passed`);
    await browser.close();
    process.exitCode = bad ? 1 : 0;
  }
})();
