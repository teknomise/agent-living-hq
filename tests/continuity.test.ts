import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  checkpointReason,
  panelButtons,
  workspaceLine,
  type ServerContinuity,
} from '../src/lib/continuity';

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
