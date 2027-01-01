import test from 'node:test';
import assert from 'node:assert/strict';
import {
  EMPTY_LAYOUT, add, assign, drop, loadLayout, parseLayout, remove, saveLayout, setMode, setRatio, shownSlots, streamTarget, swap,
  type Layout,
} from '../src/lib/multiLayout';

const with4 = (): Layout => ['a', 'b', 'c', 'd'].reduce(add, setMode(EMPTY_LAYOUT, 'grid'));
const store = () => {
  const kept = new Map<string, string>();
  return { kept, getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) };
};

test('a session is added to the first empty panel and never twice', () => {
  const two = add(add(EMPTY_LAYOUT, 'a'), 'b');
  assert.deepEqual(two.slots, ['a', 'b', null, null]);
  assert.equal(two.active, 1);
  const again = add(two, 'a');
  assert.deepEqual(again.slots, two.slots);
  assert.equal(again.active, 0);
});

test('with every shown panel taken, the active one is given over; hidden panels keep theirs', () => {
  const full = add(add(with4(), 'a'), 'b');
  const split = setMode(full, 'split');
  assert.deepEqual(add(split, 'e').slots, ['a', 'e', 'c', 'd']);
});

test('a session that is elsewhere changes places instead of appearing twice', () => {
  assert.deepEqual(assign(with4(), 0, 'c').slots, ['c', 'b', 'a', 'd']);
  assert.deepEqual(assign(with4(), 0, 'z').slots, ['z', 'b', 'c', 'd']);
});

test('a session in a hidden panel is brought to the panel asked for', () => {
  const split = setMode(with4(), 'split');
  // The active one is the first: it goes where the other one was.
  assert.deepEqual(add(split, 'd').slots, ['d', 'b', 'c', 'a']);
});

test('swap and remove leave the other panels where they are', () => {
  assert.deepEqual(swap(with4(), 0, 1).slots, ['b', 'a', 'c', 'd']);
  assert.deepEqual(remove(with4(), 1).slots, ['a', null, 'c', 'd']);
});

test('the active panel is one that is shown', () => {
  const at3 = { ...with4(), active: 3 };
  assert.equal(setMode(at3, 'split').active, 0);
  assert.deepEqual(shownSlots(setMode(at3, 'split')), [0, 1]);
  assert.deepEqual(shownSlots(at3), [0, 1, 2, 3]);
});

test('the divider stays within what can be read', () => {
  assert.equal(setRatio(EMPTY_LAYOUT, 0.9).ratio, 0.72);
  assert.equal(setRatio(EMPTY_LAYOUT, 0.1).ratio, 0.28);
  assert.equal(setRatio(EMPTY_LAYOUT, Number.NaN).ratio, 0.5);
});

test('what is kept is ids and view settings, per account', () => {
  const s = store();
  saveLayout(s, 'owner', setRatio(with4(), 0.6));
  assert.deepEqual(Object.keys(JSON.parse(s.kept.get('ahq.multi.v1.owner')!)).sort(), ['active', 'mode', 'ratio', 'slots']);
  assert.deepEqual(loadLayout(s, 'owner').slots, ['a', 'b', 'c', 'd']);
  assert.deepEqual(loadLayout(s, 'mallory'), EMPTY_LAYOUT);
});

test('what was kept is not trusted', () => {
  assert.deepEqual(parseLayout('not json'), EMPTY_LAYOUT);
  assert.deepEqual(parseLayout('null'), EMPTY_LAYOUT);
  const odd = parseLayout(JSON.stringify({ mode: 'six', slots: ['a', 'a', 7, { text: 'x' }, 'e'], active: 9, ratio: 'wide', text: 'secret' }));
  assert.deepEqual(odd, { mode: 'split', slots: ['a', null, null, null], active: 0, ratio: 0.5 });
});

test('a session that can no longer be read leaves an empty panel', () => {
  const left = drop(with4(), 'b');
  assert.deepEqual(left.slots, ['a', null, 'c', 'd']);
  assert.equal(drop(left, 'zz'), left);
});

test('one live stream: the active panel if it runs, else the first shown one that does', () => {
  const l = with4();
  assert.equal(streamTarget(l, (id) => id === 'b' || id === 'c'), 'b');
  assert.equal(streamTarget({ ...l, active: 2 }, (id) => id === 'b' || id === 'c'), 'c');
  assert.equal(streamTarget(setMode(l, 'split'), (id) => id === 'd'), null);
});
