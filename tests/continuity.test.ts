import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  checkpointReason,
  panelButtons,
  providerLines,
  runtimeLine,
  workspaceLine,
  type ServerContinuity,
} from '../src/lib/continuity';
import { queueText } from '../src/lib/queue';
import { toAttentionRequest } from '../src/lib/serverAttention';

const view = (over: Partial<ServerContinuity>): ServerContinuity => ({
  session_id: 'ses-1',
  attempt_id: 'ses-1-a1',
  phase: 'UNKNOWN',
  checkpoint: null,
  history: [],
  workspace: null,
  continuity: { mode: 'blocked_unresolved', note: '' },
  conditions: [],
  actions: [],
  audit: [],
  ...over,
});

test('only actions this panel can carry out become buttons', () => {
  const buttons = panelButtons(view({ actions: ['check_again', 'stop', 'stop_leftovers', 'send_follow_up'] }));
  assert.deepEqual(buttons.map((b) => b.action), ['check_again', 'stop_leftovers']);
});

test('nothing is offered that the server did not offer', () => {
  assert.deepEqual(panelButtons(view({})), []);
});

test('an unknown workspace state is never called unchanged', () => {
  const line = (status: string, count = 0) =>
    workspaceLine({ status, changed_count: count, changes: [], needs_review: status === 'external' });
  // Never a claim about the whole workspace: parts of it are not looked at.
  assert.match(line('unchanged'), /berkas yang diperiksa/);
  assert.match(line('unchanged'), /node_modules.*tidak diperiksa/);
  assert.match(line('external', 2), /2 berkas berubah di luar/);
  assert.match(line('undetermined'), /Tidak bisa dipastikan/);
  assert.match(line('unavailable'), /tidak tersedia/);
  assert.match(line('something_new'), /Tidak bisa dipastikan/);
  const unclaimed = workspaceLine({ status: 'undetermined', changed_count: 1, changes: [], needs_review: true });
  assert.match(unclaimed, /Perlu diperiksa/);
});

test('a reason this build does not know is shown as it is', () => {
  assert.equal(checkpointReason('instruction_completed'), 'Instruksi selesai');
  assert.equal(checkpointReason('later_reason'), 'later_reason');
});

test('what is known about the provider is said, and nothing more', () => {
  const at = new Date(2026, 11, 30, 14, 30).getTime();
  const base = { model: 'opencode/x', status: 'rate_limited', reason: 'Rate limit reached', observed_ms: at - 60_000, retry_at_ms: at, fresh: true, remaining: 'unsupported' };
  const lines = providerLines(base).join(' | ');
  assert.match(lines, /opencode\/x/);
  assert.match(lines, /batas penggunaan/i);
  assert.match(lines, /14[.:]30/);
  assert.match(lines, /Sisa kuota tidak tersedia dari runtime/);
  const unknown = providerLines({ ...base, model: null, status: 'unknown', reason: null, observed_ms: null, retry_at_ms: null, fresh: false }).join(' | ');
  assert.match(unknown, /belum diketahui/);
  assert.doesNotMatch(unknown, /pukul/);
  const spent = providerLines({ ...base, status: 'exhausted', retry_at_ms: null, fresh: false }).join(' | ');
  assert.match(spent, /habis/);
  assert.match(spent, /Waktu pemulihan tidak diketahui/);
  assert.match(spent, /pengamatan lama/);
  assert.doesNotMatch(spent, /%/);
});

test('a provider hold is not said to run by itself when it needs somebody', () => {
  const wait = (code: string) => queueText({ position: 1, reasons: [{ code }] } as never);
  assert.match(wait('PROVIDER_RATE_LIMITED'), /batas penggunaan.*Berjalan sendiri/);
  assert.match(wait('PROVIDER_AUTH_REQUIRED'), /Login/);
  assert.doesNotMatch(wait('PROVIDER_AUTH_REQUIRED'), /Berjalan sendiri/);
  assert.doesNotMatch(wait('PROVIDER_QUOTA_EXHAUSTED'), /Berjalan sendiri saat gilirannya/);
});

test('a quota item offers to try again', () => {
  const card = toAttentionRequest(
    { id: 'a', kind: 'quota', state: 'OPEN', session_id: 'ses-1234', reason: 'Kuota habis.', actions: ['retry_now'], created_ms: 1 } as never,
    'w',
  );
  assert.equal(card.title, 'Penyedia model perlu tindakan');
  assert.deepEqual(card.actions, ['retry_now']);
});

test('a wait that is over is not said to be unknown', () => {
  const over = providerLines({ model: 'p/m', status: 'exhausted', reason: null, observed_ms: 1, retry_at_ms: null, holds: false, fresh: false, remaining: 'unsupported' }).join(' | ');
  assert.match(over, /Waktu tunggu sudah lewat/);
  assert.doesNotMatch(over, /tidak diketahui/);
});

test('a held entry says where the button is', () => {
  const wait = (code: string) => queueText({ position: 1, reasons: [{ code }] } as never);
  assert.match(wait('PROVIDER_AUTH_REQUIRED'), /perlu perhatian/);
  assert.match(wait('PROVIDER_QUOTA_EXHAUSTED'), /perlu perhatian/);
});

test('an unverified runtime version is said to be that', () => {
  assert.equal(runtimeLine({ version: '2.5.1', reference: '2.5.1', compatibility: 'verified' }), 'OpenCode 2.5.1: terverifikasi.');
  assert.equal(
    runtimeLine({ version: '2.7.0', reference: '2.5.1', compatibility: 'unverified' }),
    'OpenCode 2.7.0: belum terverifikasi (acuan 2.5.1).',
  );
  assert.equal(
    runtimeLine({ version: null, reference: '2.5.1', compatibility: 'unverified' }),
    'Versi OpenCode belum diketahui (acuan 2.5.1).',
  );
});
