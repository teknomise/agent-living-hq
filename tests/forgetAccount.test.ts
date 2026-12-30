import test from 'node:test';
import assert from 'node:assert/strict';
import { forgetUnanswered, forgetView, type KeyStore } from '../src/lib/forgetAccount';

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
