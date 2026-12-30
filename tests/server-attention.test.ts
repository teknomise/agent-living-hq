import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { ServerAttentionItem } from '../src/lib/api';
import { countUnresolvedRequests } from '../src/lib/attention';
import { answerable, toAttentionRequest } from '../src/lib/serverAttention';

const item = (over: Partial<ServerAttentionItem>): ServerAttentionItem => ({
  id: 'att-1',
  kind: 'permission',
  state: 'OPEN',
  reason: 'Runtime meminta izin: edit',
  detail: { action: 'edit', resources: ['a.txt'] },
  actions: ['approve_once', 'reject'],
  session_id: 'ses-abcd1234',
  attempt_id: 'ses-abcd1234-a1',
  native_request_id: 'per_1',
  created_ms: 1,
  resolved_ms: null,
  resolved_by: null,
  decision: null,
  ...over,
});

test('open, acknowledged and unverified items are counted; closed ones are history', () => {
  const states = ['OPEN', 'ACKNOWLEDGED', 'UNVERIFIED', 'RESOLVED', 'REJECTED', 'EXPIRED', 'CANCELLED', 'SUPERSEDED'] as const;
  const all = states.map((state, i) => toAttentionRequest(item({ id: `att-${i}`, state }), 'e03-ws'));
  assert.equal(countUnresolvedRequests(all), 3);
  assert.deepEqual(all.map((r) => r.status), ['pending', 'pending', 'unknown', 'resolved', 'rejected', 'expired', 'resolved', 'resolved']);
});

test('an approval reads as approved, and the kind says what is wanted', () => {
  assert.equal(toAttentionRequest(item({ state: 'RESOLVED', decision: 'once' }), 'w').status, 'approved');
  const kinds = ['permission', 'recovery', 'blocked', 'resource', 'failure'] as const;
  assert.deepEqual(
    kinds.map((kind) => toAttentionRequest(item({ kind }), 'w').type),
    ['permission_required', 'delivery_uncertain', 'execution_blocked', 'execution_blocked', 'execution_failed'],
  );
});

test('a card whose request cannot be confirmed offers no decision', () => {
  const cards = [{ id: 'per_1' }, { id: 'per_2' }];
  const items = [item({ state: 'UNVERIFIED' }), item({ id: 'att-2', native_request_id: 'per_2' })];
  assert.deepEqual(answerable(cards, 'ses-abcd1234', items), [{ id: 'per_2' }]);
});
