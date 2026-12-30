import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ApiError } from '../src/lib/api';
import { browserStore, RequestIds, type Store } from '../src/lib/requestIds';

/** localStorage of one browser: it survives the page, so every `page()` sees the same. */
function browser() {
  const kept = new Map<string, string>();
  const storage = {
    getItem: (k: string) => kept.get(k) ?? null,
    setItem: (k: string, v: string) => void kept.set(k, v),
    removeItem: (k: string) => void kept.delete(k),
  };
  let n = 0;
  return {
    storage,
    page: (principal = 'owner') => new RequestIds(() => `id-${++n}`, browserStore(principal, storage)),
  };
}

const lost = () => Promise.reject(new TypeError('network'));
const parts = ['create', 'ws-1', 'do it', null];
const sentWith = async (ids: RequestIds, p: unknown[] = parts) => {
  let used = '';
  await ids.run(p, async (id) => (used = id));
  return used;
};

test('a lost answer keeps its id across a reload', async () => {
  const b = browser();
  await assert.rejects(b.page().run(parts, lost));
  const after = b.page();
  assert.deepEqual(after.unanswered().map((u) => [u.id, u.parts]), [['id-1', parts]]);
  assert.equal(await sentWith(after), 'id-1');
  assert.deepEqual(b.page().unanswered(), []);
});

test('the id is stored before the request leaves', async () => {
  const b = browser();
  void b.page().run(parts, () => new Promise(() => {}));
  assert.equal(b.page().unanswered()[0].id, 'id-1');
});

test('after an answer the same words are a new instruction', async () => {
  const b = browser();
  const ids = b.page();
  assert.equal(await sentWith(ids), 'id-1');
  assert.equal(await sentWith(b.page()), 'id-2');
});

test('giving up an unanswered request makes the next one new', async () => {
  const b = browser();
  await assert.rejects(b.page().run(parts, lost));
  b.page().forget('id-1');
  assert.equal(await sentWith(b.page()), 'id-2');
});

test('the same words for another target are another request', async () => {
  const b = browser();
  await assert.rejects(b.page().run(parts, lost));
  assert.equal(await sentWith(b.page(), ['create', 'ws-2', 'do it', null]), 'id-2');
});

test('another account does not see or reuse them', async () => {
  const b = browser();
  await assert.rejects(b.page('owner').run(parts, lost));
  assert.deepEqual(b.page('mallory').unanswered(), []);
});

test('a server error keeps the id, a definite refusal drops it', async () => {
  const b = browser();
  await assert.rejects(b.page().run(parts, () => Promise.reject(new ApiError(502, 'COMMAND_UNCERTAIN', ''))));
  assert.equal(b.page().unanswered().length, 1);
  await assert.rejects(b.page().run(parts, () => Promise.reject(new ApiError(400, 'INVALID_PROMPT', ''))));
  assert.equal(b.page().unanswered().length, 0);
});

test('a browser without storage still sends', async () => {
  const broken: Store = browserStore('owner', {
    getItem: () => { throw new Error('denied'); },
    setItem: () => { throw new Error('denied'); },
    removeItem: () => { throw new Error('denied'); },
  });
  const ids = new RequestIds(() => 'id-x', broken);
  assert.equal(await sentWith(ids), 'id-x');
});
