import test from 'node:test';
import assert from 'node:assert/strict';
import { sessionBadge } from '../src/lib/sessionBadge';
import type { ServerSession } from '../src/lib/api';

const s = (status: string, runtime = 'running', executor = 'responsive'): ServerSession =>
  ({ status, lifecycle: { runtime_state: runtime, executor: { state: executor } } }) as never;

test('T16 LIVE is only for a running process seen over a live stream', () => {
  assert.equal(sessionBadge(s('running'), 'live').label, 'LIVE');
  assert.equal(sessionBadge(s('running'), 'stale').label, 'DATA LAMA');
  assert.equal(sessionBadge(s('running'), 'connecting').label, 'DATA LAMA');
  assert.equal(sessionBadge(s('running', 'running', 'disconnected'), 'live').label, 'TERPUTUS');
  assert.equal(sessionBadge(s('running', 'unverified'), 'live').label, 'BELUM PASTI');
});

test('an ended, waiting or unknown session says so', () => {
  for (const [status, label] of [
    ['queued', 'ANTRE'],
    ['starting', 'MEMULAI'],
    ['completed', 'SELESAI'],
    ['failed', 'GAGAL'],
    ['cancelled', 'DIBATALKAN'],
    ['unknown', 'BELUM PASTI'],
    ['cancel_unverified', 'BELUM PASTI'],
  ]) {
    assert.equal(sessionBadge(s(status, 'ended'), 'live').label, label, status);
  }
});

test('no LIVE before the runtime is up or before the Executor answered', () => {
  assert.equal(sessionBadge(s('running', 'initializing'), 'live').label, 'MEMULAI');
  assert.equal(sessionBadge(s('running', 'starting'), 'live').label, 'MEMULAI');
  assert.equal(sessionBadge(s('running', 'running', 'unknown'), 'live').label, 'BELUM PASTI');
});

test('a running session that asks says it waits for permission', () => {
  const asking = { ...s('running', 'waiting_permission'), attention: [{ id: 'a', kind: 'permission', state: 'OPEN' }] };
  assert.equal(sessionBadge(asking as never, 'live').label, 'MENUNGGU IZIN');
  assert.equal(sessionBadge(asking as never, 'stale').label, 'DATA LAMA');
});
