import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { ServerLifecycle, ServerSession } from '../src/lib/api';
import { lifecycleText, lifecycleView } from '../src/lib/lifecycle';
import { initialLiveState, reduceLive } from '../src/lib/liveStream';
import { toAgentSession } from '../src/lib/runtimeSessions';

const yes = { available: true, reason: null };
const base: ServerLifecycle = {
  runtime_state: 'running',
  runtime_liveness: 'alive',
  executor: { state: 'responsive', since_ms: 1, last_heartbeat_ms: 5, instance_id: 'exi-1' },
  freshness: 'fresh',
  termination: { state: 'not_requested', forced: null, ended_by: null },
  containment: { level: 'DEGRADED' },
  failure: null,
  actions: { stop: yes, send_message: yes, answer_permission: yes },
};

const session = (lifecycle: ServerLifecycle | null, status = 'running', phase = 'RUNNING') =>
  ({
    id: 'ses-12345678',
    workspace_name: 'ws',
    status,
    title: 't',
    created_ms: 1,
    last_activity_ms: 1,
    event_cursor: 0,
    native_session_id: 'n',
    lifecycle,
    attempts: [
      { attempt_id: 'a1', prompt: 'p', phase, terminal: ['FAILED', 'CANCELLED'].includes(phase), started_ms: 1, ended_ms: null, output: '', blocks_new_execution: true },
    ],
  }) as unknown as ServerSession;

test('a lost Executor is never shown as an end of the work', () => {
  for (const code of ['EXECUTOR_DISCONNECTED', 'EXECUTOR_UNRESPONSIVE']) {
    const l = { ...base, failure: { code } };
    assert.match(lifecycleText(l)!, /tidak berarti pekerjaan selesai/);
    const s = toAgentSession(session(l), null, 'u');
    assert.equal(s.runtime?.running, true);
    assert.equal(s.runtime?.canFollowUp, false);
    assert.match(s.workingLabel!, /Executor/);
  }
});

test('a stop under way, an unproven stop and a proven one read differently', () => {
  const under = toAgentSession(session({ ...base, runtime_state: 'force_stopping' }), null, 'u');
  assert.match(under.workingLabel!, /Menghentikan paksa/);
  const unproven = lifecycleView({ ...base, termination: { state: 'unverified', forced: true, ended_by: 'cancel' } });
  assert.match(unproven!.termination, /Belum terbukti/);
  const proven = lifecycleView({ ...base, termination: { state: 'verified', forced: true, ended_by: 'cancel' } });
  assert.equal(proven!.termination, 'Terbukti berhenti (paksa)');
});

test('containment is shown as the server states it, never better', () => {
  assert.match(lifecycleView(base)!.containment, /^DEGRADED/);
  assert.match(lifecycleView({ ...base, containment: { level: 'UNVERIFIED' } })!.containment, /tidak dapat dijamin/);
  assert.equal(lifecycleView({ ...base, containment: { level: 'NEW' } })!.containment, 'NEW');
});

test('a crash names its cause; a server without lifecycle still works', () => {
  const l = { ...base, runtime_state: 'ended', failure: { code: 'RUNTIME_CRASHED', detail: 'Killed' } };
  const s = toAgentSession(session(l, 'failed', 'FAILED'), null, 'u');
  assert.match(JSON.stringify(s.timeline), /berhenti mendadak \(Killed\)/);
  assert.equal(toAgentSession(session(null), null, 'u').runtime?.lifecycle, null);
  assert.equal(lifecycleView(undefined), null);
});

test('a lifecycle frame changes the known Executor state and not the transcript', () => {
  const s0 = { ...initialLiveState('e1'), text: 'abc', headSeq: 4, hasSnapshot: true };
  const s1 = reduceLive(s0, { kind: 'lifecycle', executor: { state: 'unresponsive' } });
  assert.deepEqual(s1, { ...s0, executorState: 'unresponsive' });
});
