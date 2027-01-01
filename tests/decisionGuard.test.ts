import assert from 'node:assert/strict';
import { test } from 'node:test';
import { keepPlaces, rejectStillMeant, stopStillMeant } from '../src/lib/decisionGuard';
import type { ServerSession } from '../src/lib/api';

const can = (available: boolean) => ({ actions: { stop: { available }, answer_permission: { available } } }) as unknown as ServerSession['lifecycle'];
const fresh = (over: Partial<ServerSession>) => ({ id: 's', lifecycle: can(true), ...over }) as ServerSession;
const attempt = (id: string, terminal = false) => ({ attempt_id: id, terminal }) as NonNullable<ServerSession['attempts']>[number];

test('on old data a stop goes only for the attempt the server still runs', () => {
  assert.equal(stopStillMeant(fresh({ attempts: [attempt('a1')] }), 'a1'), true);
  assert.equal(stopStillMeant(fresh({ attempts: [attempt('a1', true)] }), 'a1'), false);
  assert.equal(stopStillMeant(fresh({ attempts: [attempt('a1', true), attempt('a2')] }), 'a1'), false);
  assert.equal(stopStillMeant(fresh({}), 'a1'), false);
  assert.equal(stopStillMeant(fresh({ attempts: [attempt('a1')] }), null), false);
  // The server read its record but cannot reach the runtime, or says nothing about it.
  assert.equal(stopStillMeant(fresh({ attempts: [attempt('a1')], lifecycle: can(false) }), 'a1'), false);
  assert.equal(stopStillMeant(fresh({ attempts: [attempt('a1')], lifecycle: null }), 'a1'), false);
});

test('on old data a refusal goes only for a request the server still holds', () => {
  const s = fresh({ pending_permissions: [{ id: 'p1', action: 'edit', attempt_id: 'a1' }] });
  assert.equal(rejectStillMeant(s, 'p1')?.attempt_id, 'a1');
  assert.equal(rejectStillMeant(s, 'p2'), undefined);
  assert.equal(rejectStillMeant(fresh({}), 'p1'), undefined);
  assert.equal(rejectStillMeant({ ...s, lifecycle: can(false) }, 'p1'), undefined);
});

test('an answered request keeps its place, so no other card moves under the pointer', () => {
  const one = { id: '1' };
  const two = { id: '2' };
  const both = keepPlaces([], [one, two]);
  assert.deepEqual(both.map((r) => [r.item.id, r.done]), [['1', false], ['2', false]]);
  assert.deepEqual(keepPlaces(both, [two]).map((r) => [r.item.id, r.done]), [['1', true], ['2', false]]);
  assert.deepEqual(keepPlaces(both, [two, { id: '3' }]).map((r) => [r.item.id, r.done]), [['1', true], ['2', false], ['3', false]]);
  assert.deepEqual(keepPlaces(both, []), []);
});
