import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ApiError, type ServerAttemptResources, type ServerResources, type ServerSession } from '../src/lib/api';
import { lifecycleText } from '../src/lib/lifecycle';
import { RequestIds, commandErrorText } from '../src/lib/requestIds';
import { capacityView, resourceRows } from '../src/lib/resources';
import { toAgentSession } from '../src/lib/runtimeSessions';

const MIB = 1048576;
const amounts = { cpu_milli: 1000, memory_bytes: 512 * MIB, pids: 64 };
const attempt: ServerAttemptResources = {
  reservation: { state: 'held', amounts, policy_revision: 'rp-1', executor_instance_id: 'exi-1' },
  freshness: 'fresh',
  usage: { source: 'proc', cpu_milli: 250, memory_bytes: 100 * MIB, pids: 7, measured_ms: 1, limits: amounts, limits_enforced: false },
};
const level = { host: 32768 * MIB, limit: 8192 * MIB, effective: 8192 * MIB, used: 2048 * MIB, available: 6144 * MIB };
const host: ServerResources = {
  executor: 'responsive',
  measured_ms: 1,
  freshness: 'fresh',
  capacity: { cpu_milli: level, memory_bytes: level, pids: level },
  policy: { revision: 'rp-1', budget: [3000, 6144 * MIB, 700], attempt: [750, 1536 * MIB, 175] },
  enforcement: { state: 'not_enforced', missing: ['CGROUP_NOT_DELEGATED'] },
  containment: 'DEGRADED',
  slots: { limit: 1, held: 0, unresolved: 0 },
  reserved: { cpu_milli: 0, memory_bytes: 0, pids: 0 },
  used_by_executions: { cpu_milli: 0, memory_bytes: 0, pids: 0 },
  admission: { decision: 'admitted', reasons: [] },
};
const row = (r: ServerAttemptResources, name: string) => new Map(resourceRows(r)).get(name)!;

test('usage and reservation are separate rows with their own numbers', () => {
  assert.deepEqual([row(attempt, 'CPU dipakai'), row(attempt, 'Memori dipakai'), row(attempt, 'Proses/thread')], ['0.25 CPU', '100 MiB', '7']);
  assert.equal(row(attempt, 'Jatah'), '1.00 CPU · 512 MiB · 64');
  assert.equal(row(attempt, 'Reservasi'), 'ditahan');
  assert.match(row(attempt, 'Batas kernel'), /belum diterapkan/);
});

test('what was not measured is called unknown and never zero', () => {
  const partly = { ...attempt, usage: { ...attempt.usage!, cpu_milli: null } };
  assert.equal(row(partly, 'CPU dipakai'), 'tidak diketahui');
  assert.equal(row({ ...attempt, usage: { source: null, measured_ms: 1 } }, 'Pemakaian'), 'belum terukur');
  assert.equal(row({ ...attempt, usage: null }, 'Pemakaian'), 'belum terukur');
  assert.match(row({ ...attempt, freshness: 'stale' }, 'Terukur'), /data lama/);
  assert.match(capacityView({ ...host, capacity: null, freshness: 'unknown' }).summary, /belum diketahui/);
  const sum = { ...host, used_by_executions: { cpu_milli: null, memory_bytes: null, pids: null } };
  assert.match(capacityView(sum).summary, /dipakai agen tidak diketahui/);
});

test('the capacity line shows the effective limit, and why nothing can start', () => {
  const free = capacityView(host);
  assert.equal(free.blocked, null);
  assert.match(free.summary, /Slot terpakai 0\/1 · memori tersedia 6\.0 GiB dari 8\.0 GiB/);
  assert.match(free.summary, /containment DEGRADED · batas belum diterapkan kernel/);
  const full = capacityView({ ...host, admission: { decision: 'refused', reasons: [{ code: 'DISK_PRESSURE' }, { code: 'NEW' }] } });
  assert.equal(full.blocked, 'Ruang disk hampir habis. NEW Sesi baru akan mengantre.');
  assert.match(capacityView({ ...host, freshness: 'stale' }).summary, /^⚠️ Data lama/);
  // The numbers are the caller's own; that others use the host is said without any number of theirs.
  assert.doesNotMatch(free.summary, /pekerjaan lain/);
  const shared = capacityView({ ...host, slots: { ...host.slots, elsewhere: true } });
  assert.match(shared.summary, /sebagian slot dipakai pekerjaan lain/);
});

test('a refusal says why, and the next try is a new command', async () => {
  const no = new ApiError(409, 'CAPACITY_INSUFFICIENT', 'x', 'MEMORY_CAPACITY_INSUFFICIENT');
  assert.match(commandErrorText(no, ''), /Memori .* tidak cukup\. Instruksi ini belum dijalankan/);
  const busy = new ApiError(409, 'RUNTIME_BUSY', 'x', 'UNRESOLVED_EXECUTION');
  assert.match(commandErrorText(busy, ''), /belum terbukti berhenti/);
  assert.match(commandErrorText(new ApiError(409, 'RUNTIME_BUSY', 'x'), ''), /Sedang digunakan pekerjaan lain/);
  let n = 0;
  const ids = new RequestIds(() => `id-${++n}`);
  const seen: string[] = [];
  for (const code of ['CAPACITY_INSUFFICIENT', 'POLICY_CHANGED', 'LIMIT_NOT_APPLIED']) {
    await assert.rejects(ids.run(['create'], async (id) => { seen.push(id); throw new ApiError(502, code, 'x'); }));
  }
  assert.deepEqual(seen, ['id-1', 'id-2', 'id-3']);
});

test('the session carries the rows; a server without them still works', () => {
  const s = { id: 'ses-12345678', workspace_name: 'ws', status: 'running', title: 't', created_ms: 1, last_activity_ms: 1, event_cursor: 0, native_session_id: null, attempts: [], resources: attempt } as unknown as ServerSession;
  assert.equal(toAgentSession(s, null, 'u').runtime?.resources.length, 7);
  assert.deepEqual(toAgentSession({ ...s, resources: undefined }, null, 'u').runtime?.resources, []);
});

test('an end by the memory limit is named, with the limit', () => {
  const l = { failure: { code: 'RUNTIME_OUT_OF_MEMORY', detail: '512 MiB' } };
  assert.match(lifecycleText(l as never)!, /batas memori .*\(512 MiB\)/);
});
