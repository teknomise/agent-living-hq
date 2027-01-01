// E05 Batch 5.1: what the browser does about a login that ends or changes.
import assert from 'node:assert/strict';
import test from 'node:test';
import { api, ApiError, endIdentity, onIdentityLost, showIdentity } from '../src/lib/api';
import {
  attemptLogout,
  clearLogoutPending,
  forgetHeldMark,
  LOGOUT_PENDING_KEY,
  markLogoutPending,
  pendingLogout,
} from '../src/lib/authSession';

function store() {
  const map = new Map<string, string>();
  return {
    map,
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => void map.set(k, v),
    removeItem: (k: string) => void map.delete(k),
  };
}

const answer = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

type Call = { url: string; headers: Record<string, string> };

/** Replaces `fetch` for one test. */
function server(reply: (call: Call) => Response | Promise<Response>): Call[] {
  const calls: Call[] = [];
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const call = { url, headers: init.headers as Record<string, string> };
    calls.push(call);
    return reply(call);
  }) as typeof fetch;
  return calls;
}

test.beforeEach(() => {
  endIdentity();
  onIdentityLost(null);
});

test('the pending logout keeps the account name and nothing else', () => {
  const local = store();
  markLogoutPending(local, 'owner');
  assert.deepEqual(pendingLogout(local), { principal: 'owner' });
  assert.deepEqual(Object.keys(JSON.parse(local.map.get(LOGOUT_PENDING_KEY)!)), ['principal']);
  clearLogoutPending(local);
  assert.equal(pendingLogout(local), null);
});

test('an unreadable mark still counts as a logout that is not confirmed', () => {
  const local = store();
  local.setItem(LOGOUT_PENDING_KEY, '{');
  assert.deepEqual(pendingLogout(local), { principal: null });
});

for (const [name, reply, outcome] of [
  ['the server ends the login', () => Promise.resolve({ logged_out: true }), 'confirmed'],
  ['there is no login left', () => Promise.reject(new ApiError(401, 'SESSION_INVALID', 'x')), 'confirmed'],
  ['another account signed in meanwhile', () => Promise.reject(new ApiError(409, 'IDENTITY_CHANGED', 'x')), 'superseded'],
  ['the server keeps it, the database has not taken it', () => Promise.reject(new ApiError(503, 'LOGOUT_UNCONFIRMED', 'x', null, true)), 'held'],
  ['the server could not keep it', () => Promise.reject(new ApiError(503, 'LOGOUT_UNCONFIRMED', 'x', null, false)), 'volatile'],
  ['the network is gone', () => Promise.reject(new ApiError(0, 'NETWORK_ERROR', 'x')), 'unreached'],
  ['a proxy answers for the server', () => Promise.reject(new ApiError(502, 'HTTP_502', 'x')), 'unreached'],
  ['the request is refused', () => Promise.reject(new ApiError(403, 'CSRF_FAILED', 'x')), 'unreached'],
  ['the answer is not a confirmation', () => Promise.resolve({}), 'unreached'],
] as const) {
  test(`logout: ${name} -> ${outcome}`, async () => {
    const local = store();
    markLogoutPending(local, 'owner');
    assert.equal(await attemptLogout(local, reply), outcome);
    // Only what ends the login takes the mark away.
    assert.equal(pendingLogout(local) === null, outcome === 'confirmed' || outcome === 'superseded');
  });
}

test('what the server says about keeping a logout reaches the caller', async () => {
  server(() => answer(503, { error: 'x', error_code: 'LOGOUT_UNCONFIRMED', held: true }));
  await assert.rejects(api.logout('owner'), (e: ApiError) => e.held === true);
});

test('every request says which account the page shows', async () => {
  const calls = server(() => answer(200, {}));
  await api.me();
  showIdentity('tim ä');
  await api.workspaces();
  assert.equal(calls[0].headers['x-ahq-principal'], undefined);
  assert.equal(calls[1].headers['x-ahq-principal'], 'tim%20%C3%A4');
});

test('an answer that arrives after the account changed is not applied', async () => {
  let release: (r: Response) => void = () => {};
  server(() => new Promise<Response>((r) => (release = r)));
  showIdentity('owner');
  const late = api.session('s1');
  endIdentity();
  showIdentity('eve');
  release(answer(200, { id: 's1', title: 'of owner' }));
  await assert.rejects(late, (e: ApiError) => e.code === 'STALE_IDENTITY');
});

for (const [status, code] of [[401, 'SESSION_INVALID'], [409, 'IDENTITY_CHANGED'], [403, 'REVOKED']] as const) {
  test(`a request refused with ${code} tells the page once that its account is gone`, async () => {
    server(() => answer(status, { error: 'x', error_code: code }));
    let told = 0;
    onIdentityLost(() => told++);
    showIdentity('owner');
    await assert.rejects(api.sessions());
    assert.equal(told, 1);
  });
}

test('checking who is signed in and signing in never report a lost account', async () => {
  server(() => answer(401, { error: 'x', error_code: 'SESSION_INVALID' }));
  let told = 0;
  onIdentityLost(() => told++);
  showIdentity('owner');
  await assert.rejects(api.me());
  await assert.rejects(api.login('owner', 'wrong'));
  await assert.rejects(api.logout('owner'));
  assert.equal(told, 0);
});

test('a logout names the account that asked for it, also after the page let go of it', async () => {
  const calls = server(() => answer(200, { logged_out: true }));
  endIdentity();
  await api.logout('owner');
  assert.equal(calls[0].headers['x-ahq-principal'], 'owner');
  assert.equal(calls[0].headers['x-ahq-csrf'], '1');
});

// --- found by the independent review -----------------------------------------

test('a mark that cannot be stored is still held by the page', () => {
  const full = { ...store(), setItem: () => { throw new Error('quota'); } };
  markLogoutPending(full, 'owner');
  assert.deepEqual(pendingLogout(full), { principal: 'owner' });
  clearLogoutPending(full);
  assert.equal(pendingLogout(full), null);
});

test('without a mark no logout is sent: it would end whoever is signed in now', async () => {
  let sent = 0;
  assert.equal(await attemptLogout(store(), () => Promise.resolve(++sent)), 'superseded');
  assert.equal(sent, 0);
});

test('a sign-in waits for the logout that is on its way', async () => {
  const order: string[] = [];
  let release: (r: Response) => void = () => {};
  server(({ url }) => {
    order.push(url);
    return url.endsWith('/logout') ? new Promise<Response>((r) => (release = r)) : answer(200, {});
  });
  const out = api.logout('owner');
  const back = api.login('eve', 'x');
  await new Promise((r) => setTimeout(r, 10));
  assert.deepEqual(order, ['/api/auth/logout']);
  release(answer(200, { logged_out: true }));
  await Promise.all([out, back]);
  assert.deepEqual(order, ['/api/auth/logout', '/api/auth/login']);
});

test('the answers about the login itself count, whatever the page let go of meanwhile', async () => {
  let release: (r: Response) => void = () => {};
  server(() => new Promise<Response>((r) => (release = r)));
  const out = api.logout('owner');
  await new Promise((r) => setTimeout(r, 10));
  endIdentity();
  release(answer(200, { logged_out: true }));
  assert.deepEqual(await out, { logged_out: true });
});

// --- found by the second look of the review ----------------------------------

test('a retry that waited behind a sign-in is not sent: it would end the new login', async () => {
  const local = store();
  markLogoutPending(local, 'owner');
  const order: string[] = [];
  let release: (r: Response) => void = () => {};
  server(({ url }) => {
    order.push(url);
    return new Promise<Response>((r) => (release = r));
  });
  const back = api.login('owner', 'x', () => clearLogoutPending(local));
  const retry = attemptLogout(local, (p) => api.logout(p, () => pendingLogout(local) !== null));
  await new Promise((r) => setTimeout(r, 10));
  release(answer(200, {}));
  await back;
  assert.equal(await retry, 'superseded');
  assert.deepEqual(order, ['/api/auth/login']);
});

test('a signal from another tab does not remove the stored mark', () => {
  const local = store();
  markLogoutPending(local, 'owner');
  forgetHeldMark();
  assert.deepEqual(pendingLogout(local), { principal: 'owner' });
});

test('no sign-in comes between asking whether the login ended and acting on it', async () => {
  const order: string[] = [];
  let release: (r: Response) => void = () => {};
  server(({ url }) => {
    order.push(url);
    return url === '/api/me' ? new Promise<Response>((r) => (release = r)) : answer(200, {});
  });
  const asked = api.ifStillEnded(() => order.push('acted'));
  const back = api.login('eve', 'x');
  await new Promise((r) => setTimeout(r, 10));
  assert.deepEqual(order, ['/api/me']);
  release(answer(401, { error: 'x', error_code: 'LOGOUT_UNCONFIRMED' }));
  assert.equal(await asked, true);
  await back;
  assert.deepEqual(order, ['/api/me', 'acted', '/api/auth/login']);
});

test('a login that is there again is left alone', async () => {
  server(() => answer(200, { principal: 'eve' }));
  let acted = false;
  assert.equal(await api.ifStillEnded(() => (acted = true)), false);
  assert.equal(acted, false);
});
