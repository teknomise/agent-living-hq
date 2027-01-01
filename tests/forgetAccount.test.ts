import test from 'node:test';
import assert from 'node:assert/strict';
import { forgetUnanswered, forgetUnansweredOf, forgetView, tabAccount, type KeyStore } from '../src/lib/forgetAccount';

function store(initial: Record<string, string>): KeyStore & { keys(): string[] } {
  const kept = new Map(Object.entries(initial));
  return {
    get length() { return kept.size; },
    key: (i) => [...kept.keys()][i] ?? null,
    removeItem: (k) => void kept.delete(k),
    keys: () => [...kept.keys()],
  };
}

test('a login that ends leaves no view state or notification history', () => {
  const session = store({ 'ahq.ui.v1': '{"sessionId":"ses-a"}' });
  const local = store({ 'ahq.notified.v1': '["att-a"]', 'ahq.notify.v1': '{"muted":true}' });
  forgetView(session, local);
  assert.deepEqual(session.keys(), []);
  // Sound and notification switches belong to this device, not to the account.
  assert.deepEqual(local.keys(), ['ahq.notify.v1']);
});

test('another account signing in removes what the earlier one had not had answered', () => {
  const local = store({ 'ahq.unanswered.alfa': '{}', 'ahq.unanswered.bravo': '{}', 'other': '1' });
  forgetUnanswered(local, 'bravo');
  assert.deepEqual(local.keys(), ['ahq.unanswered.bravo', 'other']);
  forgetUnanswered(local);
  assert.deepEqual(local.keys(), ['other']);
});

test('a logout drops the unanswered instructions of that account only', () => {
  const map = new Map([['ahq.unanswered.owner', '{}'], ['ahq.unanswered.eve', '{}']]);
  const local = {
    get length() { return map.size; },
    key: (i: number) => [...map.keys()][i] ?? null,
    removeItem: (k: string) => void map.delete(k),
  };
  forgetUnansweredOf(local, 'owner');
  assert.deepEqual([...map.keys()], ['ahq.unanswered.eve']);
  // An account that is not known: nothing is dropped, they still protect from sending twice.
  forgetUnansweredOf(local, null);
  assert.deepEqual([...map.keys()], ['ahq.unanswered.eve']);
});

/** A tab whose storage takes no more until something is removed. */
function full(initial: Record<string, string>) {
  const map = new Map(Object.entries(initial));
  let room = false;
  return {
    map,
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => {
      if (!room) throw new Error('QuotaExceededError');
      map.set(k, v);
    },
    removeItem: (k: string) => void (room = map.delete(k) || room),
    get length() { return map.size; },
    key: (i: number) => [...map.keys()][i] ?? null,
  };
}

test('a full storage still says whose view the tab held', () => {
  const session = full({ 'ahq.tab-account.v1': 'owner', 'ahq.drafts.v1': '{"a":"rahasia"}' });
  assert.equal(tabAccount(session, full({}), 'eve'), 'owner');
  assert.equal(session.map.has('ahq.drafts.v1'), false);
  assert.equal(session.map.get('ahq.tab-account.v1'), 'eve');
});

test('a storage that takes nothing keeps nothing and does not ask to start over for ever', () => {
  const session = store({ 'ahq.tab-account.v1': 'owner', 'ahq.drafts.v1': '{}' });
  const broken = { ...session, getItem: () => 'owner', setItem: () => { throw new Error('no'); } };
  assert.equal(tabAccount(broken, store({}), 'eve'), null);
  assert.deepEqual(session.keys(), ['ahq.tab-account.v1']);
});

test('a view that no account is named for is not taken over by whoever is here', () => {
  const plain = (initial: Record<string, string>) => {
    const map = new Map(Object.entries(initial));
    return {
      map,
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => void map.set(k, v),
      removeItem: (k: string) => void map.delete(k),
      get length() { return map.size; },
      key: (i: number) => [...map.keys()][i] ?? null,
    };
  };
  const before = plain({ 'ahq.drafts.v1': '{"ses-a":"rahasia"}' });
  assert.equal(tabAccount(before, plain({}), 'eve'), '');
  assert.equal(before.map.has('ahq.drafts.v1'), false);
  // Asked again it is named, so nothing starts over a second time.
  assert.equal(tabAccount(before, plain({}), 'eve'), 'eve');
  // A tab that holds nothing of anybody starts as it is.
  assert.equal(tabAccount(plain({ 'ahq.drafts.v1': '{}', 'ahq.ui.v1': '{"tab":"office"}' }), plain({}), 'eve'), null);
});
