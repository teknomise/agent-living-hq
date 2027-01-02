// E05 Batch 5.1.1: a logout kept across a restart, a workspace taken away while it is on screen, and
// an account that changes under two tabs. Real Chrome -> built UI -> Control Plane -> Executor,
// deterministic runtime, real SurrealDB.
// usage: SP=<scratch> ../../e05-batch-03-3/tests/run.sh fake ../../e05-batch-05-1-1/tests/closing.cjs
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

  let running = '', inB = '', a = '', b = '';
  try {
    await A.goto(URL);
    await secondAccount();
    await signIn(A, OWNER);
    // The owner has two workspaces: A (e07-ws) and B (e07-other), with a session in each.
    a = (await api(A, 'POST', '/workspaces', { name: 'e07-ws' })).body.id;
    b = (await api(A, 'POST', '/workspaces', { name: 'e07-other' })).body.id;
    await api(A, 'PUT', '/me/workspace', { workspace_id: b });
    inB = (await api(A, 'POST', '/sessions', { workspace_id: b, prompt: 'answer MILIK-B', client_request_id: 'e0551-b-00001' })).body.id;
    await until('ended', async () => (await api(A, 'GET', `/sessions/${inB}`)).body.status === 'completed', 40000);
    running = (await api(A, 'POST', '/sessions', { workspace_id: a, prompt: `HOLD ${OWNER_MARK}`, client_request_id: 'e0551-a-00001' })).body.id;
    check('setup: two accounts; the owner has a session in each of two workspaces', Boolean(running && inB), `${running} ${inB}`);

    const showBoth = async (page) => {
      await page.evaluate((v) => localStorage.setItem('ahq.multi.v1.owner', v), J({ mode: 'split', slots: [running, inB, null, null], active: 0, ratio: 0.5 }));
      await page.reload();
      await atApp(page);
      await page.getByRole('tab', { name: /Multi/ }).first().click();
      await until('both panels', async () => (await seen(page)).includes(OWNER_MARK) && (await seen(page)).includes('MILIK-B'));
    };
    const onMulti = async (page) => (await page.locator('[data-multi]').count()) === 1;
    const text = async (page) => (await notice(page).count()) ? (await notice(page).innerText()) : '';

    await scenario('T11 another account signs in, two tabs open, nobody logs out', async () => {
      await signIn(A, OWNER);
      await showBoth(A);
      const B = watch(await context.newPage());
      await B.goto(URL);
      await atApp(B);
      await showBoth(B);
      const asked = [];
      const count = (r) => asked.push(r.url().replace(/^.*\/api/, '').replace(/\?.*$/, ''));
      context.on('request', count);
      const C = watch(await context.newPage());
      await C.goto(URL + 'api/healthz');
      const login = await api(C, 'POST', '/auth/login', { principal: EVE[0], password: EVE[1] });
      check('the cookie is eve\'s now', login.status === 200, `HTTP ${login.status}`);
      const gone = await until('both left', async () => !(await seen(A)).includes(OWNER_MARK) && !(await seen(B)).includes(OWNER_MARK) && (await atApp(A, 200)) && (await atApp(B, 200)), 20000);
      check('T11 both tabs show the new account', Boolean(gone));
      check('T11 both stay on the view that was open', (await onMulti(A)) && (await onMulti(B)));
      check('T11 neither shows anything of the owner', ![await seen(A), await seen(B)].some((t) => t.includes(OWNER_MARK) || t.includes('MILIK-B')));
      await sleep(3000);
      const settled = asked.length;
      await sleep(8000);
      const later = asked.slice(settled);
      check('T11 no tab sends a logout', !asked.includes('/auth/logout'), J(asked.filter((u) => u.startsWith('/auth'))));
      check('T11 the tabs come to rest', later.filter((u) => u === '/me').length <= 4, `${later.length} requests in 8 s: ${J(later.slice(0, 8))}`);
      check('T11 the new login stands', (await me(A)).body?.principal === 'eve');
      context.off('request', count);
      await shot(A, '01-two-tabs-eve');
    });

    await scenario('T02 T03 T04 the server takes a logout it cannot store, then restarts', async () => {
      await signIn(A, OWNER);
      await showBoth(A);
      const eveContext = await newContext();
      const E = await eveContext.newPage();
      await signIn(E, EVE);
      sql("DEFINE EVENT boom ON auth_session WHEN true THEN { THROW 'injected' };");
      await out(A);
      await until('notice', async () => (await text(A)).includes('sudah menerima'), 8000);
      check('T02 the page says the server took it and has not stored it', (await text(A)).includes('sudah menerima') && (await text(A)).includes('belum tersimpan'), (await text(A)).slice(0, 120));
      await shot(A, '02-logout-held');
      await restart('/work/cp.sh');
      const r = await me(A);
      check('T03 after a restart the login is still refused', r.status === 401 && r.body?.error_code === 'LOGOUT_UNCONFIRMED', `${r.status} ${r.body?.error_code}`);
      check('T06 the other account stays signed in', (await me(E)).status === 200);
      await A.reload();
      await until('notice', async () => (await text(A)).includes('sudah menerima'), 8000);
      check('T05 a reload does not sign in again', (await gate(A).count()) === 1 && (await app(A).count()) === 0);
      sql('REMOVE EVENT boom ON auth_session;');
      const ended = await until('stored', async () => sql("SELECT VALUE revoked FROM auth_session WHERE principal='owner' AND revoked=false;")[0].length === 0, 15000);
      check('T04 the database gets the logout without anybody asking', Boolean(ended));
      await A.getByRole('button', { name: 'Coba keluar lagi' }).click();
      await until('gone', async () => (await notice(A).count()) === 0, 8000);
      // The cookie stays: an answer that ends nothing must not clear a newer one. Nobody accepts it.
      check('T04 the repeat confirms it', (await notice(A).count()) === 0 && (await me(A)).status === 401);
      await eveContext.close();
    });

    await scenario('a request that may never have arrived is said as such', async () => {
      await signIn(A, OWNER);
      await showBoth(A);
      await context.setOffline(true);
      await out(A);
      await until('notice', async () => (await text(A)).includes('mungkin belum sampai'), 8000);
      check('offline: the page says the request may not have arrived', (await text(A)).includes('mungkin belum sampai'), (await text(A)).slice(0, 120));
      await shot(A, '03-logout-unreached');
      await context.setOffline(false);
      await A.reload();
      await until('done', async () => (await gate(A).count()) === 1 && (await notice(A).count()) === 0, 10000);
    });

    await scenario('T08 T09 T10 workspace A is taken away while it is on screen', async () => {
      await signIn(A, OWNER);
      await showBoth(A);
      await shot(A, '04-both-workspaces');
      const t0 = Date.now();
      sql(`UPDATE workspace SET owner_principal='nobody' WHERE name='e07-ws';`);
      const left = await until('A gone', async () => !(await seen(A)).includes(OWNER_MARK), 20000);
      check('T08 T09 what is of workspace A leaves the screen', Boolean(left), `${Date.now() - t0} ms`);
      check('T08 workspace B stays on screen, the account stays signed in', (await seen(A)).includes('MILIK-B') && (await app(A).count()) === 1 && (await me(A)).status === 200);
      await shot(A, '05-workspace-a-gone');
      const read = await api(A, 'GET', `/sessions/${running}`);
      const cancel = await api(A, 'POST', `/sessions/${running}/cancel`, {});
      check('T10 workspace A cannot be read or commanded', read.status === 403 && cancel.status === 403, `${read.status} ${cancel.status}`);
      check('T08 workspace B can', (await api(A, 'GET', `/sessions/${inB}`)).status === 200);
      await sleep(3000);
      const late = A.frames_.filter((f) => f.at > t0 + 5000 && f.text.includes(running));
      check('T09 no later frame speaks of workspace A', late.length === 0, `${late.length}`);
      await A.getByRole('tab', { name: /Comm/ }).first().click();
      await sleep(1500);
      check('T09 nor does Comms', !(await seen(A)).includes(OWNER_MARK));
      // S4 (batch 5.2): the work of the former owner is cancelled by the system, and the claim on the
      // session is held for as long as the stop is not proven.
      const phaseOf = () => sql(`SELECT VALUE phase FROM execution_attempt WHERE sid='${running}';`)[0];
      const claimOf = () => sql(`SELECT VALUE attempt_id FROM session_active_attempt WHERE sid='${running}';`)[0];
      let releasedEarly = '';
      const phase = await until('cancelled', async () => {
        const claim = claimOf();
        const now = phaseOf();
        // The claim was read first: when it was already gone, the end must already be there.
        if (claim.length === 0 && J(now) !== J(['CANCELLED'])) releasedEarly = J(now);
        return J(now) === J(['CANCELLED']) ? now : null;
      }, 30000);
      check('T12 the work of workspace A was cancelled by the system', J(phase) === J(['CANCELLED']), J(phase));
      check('T12 the claim was never released before the end was proven', releasedEarly === '', releasedEarly);
      check('T12 the claim is released after the proven stop', claimOf().length === 0, J(claimOf()));
    });

    await scenario('review: a session read earlier goes with its workspace', async () => {
      sql(`UPDATE workspace SET owner_principal='owner' WHERE name='e07-ws';`);
      await signIn(A, OWNER);
      // Its detail is read (Comms), then the other one is opened: only the list still holds it.
      for (const id of [running, inB]) {
        await A.evaluate((id) => sessionStorage.setItem('ahq.ui.v1', JSON.stringify({ tab: 'communication', sessionId: id })), id);
        await A.reload();
        await atApp(A);
        await until('shown', async () => (await seen(A)).includes(id === running ? OWNER_MARK : 'MILIK-B'));
      }
      await A.evaluate((id) => sessionStorage.setItem('ahq.ui.v1', JSON.stringify({ tab: 'communication', sessionId: id })), running);
      await A.reload();
      await atApp(A);
      await until('A read', async () => (await seen(A)).includes(OWNER_MARK));
      await A.getByText(/MILIK-B/).first().click();
      await sleep(800);
      sql(`UPDATE workspace SET owner_principal='nobody' WHERE name='e07-ws';`);
      const left = await until('gone', async () => !(await seen(A)).includes(OWNER_MARK), 20000);
      check('review: nothing of the taken workspace stays in the list or the view', Boolean(left), (await seen(A)).includes(OWNER_MARK) ? 'still shown' : '');
      // The list of workspaces is asked again after the sessions went: waited for, at most 5 s.
      const offered = () => A.locator('select[aria-label=Workspace] option').allInnerTexts();
      const asked = Date.now();
      await until('no longer offered', async () => !(await offered()).some((n) => n.includes('e07-ws')), 5000).catch(() => {});
      const names = await offered();
      check('review: the workspace is no longer offered', !names.some((n) => n.includes('e07-ws')), `${J(names)} after ${Date.now() - asked} ms`);
    });

    await scenario('review: an answer asked before the workspace was taken arrives after', async () => {
      sql(`UPDATE workspace SET owner_principal='owner' WHERE name='e07-ws';`);
      await signIn(A, OWNER);
      await showBoth(A);
      let held = false, release;
      const freed = new Promise((r) => (release = r));
      await A.route(`**/api/sessions/${running}`, async (route) => {
        if (held) return route.continue();
        held = true;
        const response = await route.fetch();
        await freed;
        await route.fulfill({ response }).catch(() => {});
      });
      await until('a held answer', async () => held, 15000);
      sql(`UPDATE workspace SET owner_principal='nobody' WHERE name='e07-ws';`);
      await until('gone', async () => !(await seen(A)).includes(OWNER_MARK), 20000);
      await sleep(1000);
      release();
      await sleep(3000);
      const inMulti = (await seen(A)).includes(OWNER_MARK);
      await A.getByRole('tab', { name: /Comm/ }).first().click();
      await sleep(1500);
      check('review: the late answer does not bring workspace A back', held && !inMulti && !(await seen(A)).includes(OWNER_MARK), `held ${held}, in Multi ${inMulti}`);
    });

    await scenario('review: late word about a logout', async () => {
      await signIn(A, OWNER);
      // An answer about a replaced login arrives: the one the browser holds now stays.
      let lies = 1;
      await A.route('**/api/me', (route) => (lies-- > 0 ? route.fulfill({ status: 401, json: { error: 'x', error_code: 'LOGOUT_UNCONFIRMED' } }) : route.continue()));
      const asked = [];
      const count = (r) => asked.push(r.url().replace(/^.*\/api/, ''));
      context.on('request', count);
      await A.evaluate(() => window.dispatchEvent(new Event('focus')));
      await sleep(5500);
      await A.evaluate(() => window.dispatchEvent(new Event('focus')));
      await sleep(2500);
      check('review: a late answer about an old login signs nobody out', lies <= 0 && !asked.includes('/auth/logout') && (await app(A).count()) === 1, `asked ${J(asked.filter((u) => u.startsWith('/auth') || u === '/me'))}`);
      context.off('request', count);
      await A.unroute('**/api/me');
      // A late "logged out" from another tab while a newer logout is not confirmed.
      const B = watch(await context.newPage());
      await B.goto(URL + 'api/healthz');
      await context.setOffline(true);
      await out(A);
      await until('notice', async () => (await text(A)).includes('belum terkonfirmasi'), 8000);
      await context.setOffline(false);
      await B.evaluate(() => new BroadcastChannel('ahq.auth').postMessage('logged-out'));
      await sleep(1500);
      check('review: the notice and its retry stay', (await text(A)).includes('belum terkonfirmasi') && (await A.getByRole('button', { name: 'Coba keluar lagi' }).count()) === 1);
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
