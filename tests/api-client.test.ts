import { test } from 'node:test';
import assert from 'node:assert/strict';

import { errorCodeOf, isAuthError, mergeEvents } from '../src/lib/api';

test('mergeEvents dedupes by event_id and orders by stream_seq', () => {
  const a = { event_id: 's:g1:2', stream_seq: 2, text: 'b' };
  const b = { event_id: 's:g1:1', stream_seq: 1, text: 'a' };
  const dup = { event_id: 's:g1:2', stream_seq: 2, text: 'b-copy' };
  const merged = mergeEvents([a], [dup, b]);
  assert.deepEqual(
    merged.map((e) => e.stream_seq),
    [1, 2],
  );
  assert.equal(merged.length, 2);
});

test('mergeEvents is idempotent for replayed batches', () => {
  const batch = [
    { event_id: 's:g1:1', stream_seq: 1 },
    { event_id: 's:g1:2', stream_seq: 2 },
  ];
  const once = mergeEvents([], batch);
  const twice = mergeEvents(once, batch);
  assert.deepEqual(twice, once);
});

test('error mapping helpers classify auth failures', () => {
  assert.equal(isAuthError(401), true);
  assert.equal(isAuthError(403), false);
  assert.equal(isAuthError(200), false);
  assert.equal(errorCodeOf({ error_code: 'CSRF_FAILED' }), 'CSRF_FAILED');
  assert.equal(errorCodeOf({ error: 'plain message' }), 'plain message');
  assert.equal(errorCodeOf(null), 'UNKNOWN');
  assert.equal(errorCodeOf('nope'), 'UNKNOWN');
});
