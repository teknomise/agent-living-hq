import test from 'node:test';
import assert from 'node:assert/strict';
import { permissionBrief, plain, workSummary } from '../src/lib/panelSummary';
import { toAgentSession } from '../src/lib/runtimeSessions';
import type { ServerSession } from '../src/lib/api';

test('plain takes the Markdown signs off and keeps the words', () => {
  assert.equal(plain('## Ringkasan\n\nSaya **baca** `a.ts` dan [panduan](http://x).'), 'Ringkasan Saya baca a.ts dan panduan.');
  assert.equal(plain('Contoh:\n\n```ts\nconst a = 1;\n```\nSelesai.'), 'Contoh: [kode] Selesai.');
  assert.equal(plain('```ts\nbelum ditutup'), '[kode]');
  assert.equal(plain('| Kasus | Jawaban |\n|---|---|\n| Tanpa token | 401 |'), 'Kasus Jawaban Tanpa token 401');
  assert.equal(plain('> catatan\n- satu\n2. dua'), 'catatan satu dua');
});

test('a short command is read whole on the card; a change of a file is not', () => {
  const command = permissionBrief({ id: 'p', action: 'shell', resources: ['echo ONE > one.txt'], patch: null, extra: null, message: null });
  assert.deepEqual(command, { target: 'echo ONE > one.txt', summary: null, whole: true });
  const edit = permissionBrief({ id: 'p', action: 'edit', resources: ['src/a.ts', 'src/b.ts'], extra: null, patch: '--- a\n+++ b\n@@ -1 +1,2 @@\n-x\n+y\n+z\n', message: null });
  assert.deepEqual(edit, { target: 'src/a.ts (+1 lainnya)', summary: 'Perubahan: +2 baris, −1 baris', whole: false });
  assert.equal(permissionBrief({ id: 'p', action: 'shell', resources: ['a\nb'], patch: null, extra: null, message: null }).whole, false);
  assert.equal(permissionBrief({ id: 'p', action: 'shell', resources: ['x'.repeat(200)], patch: null, extra: null, message: null }).whole, false);
});

test('the summary says what was asked and what happened last', () => {
  const user = { id: 'u', kind: 'user_message' as const, authorName: 'o', text: 'Perbaiki **uji** sesi' };
  const agent = { id: 'a', kind: 'agent_message' as const, authorName: 'x', text: 'Selesai, `semua` lulus.' };
  const tool = { id: 't', title: 'bash: npm test', status: 'running' as const, icon: 'terminal' as const, duration: '', detail: '' };
  assert.deepEqual(workSummary([user, agent]), { task: 'Perbaiki uji sesi', latest: 'Selesai, semua lulus.' });
  assert.equal(workSummary([user, { ...agent, activities: [tool] }]).latest, 'bash: npm test (berjalan)');
  assert.equal(workSummary([user, { ...agent, text: '', notices: [{ tone: 'error', title: 'Kuota habis.' }] }]).latest, 'Kuota habis.');
  // A newer instruction without an answer yet: the old answer is not told as its activity.
  assert.equal(workSummary([user, agent, { ...user, id: 'u2', text: 'Lagi' }]).latest, null);
  assert.deepEqual(workSummary([]), { task: null, latest: null });
});

const asks = (action: string, resources: string[], metadata?: Record<string, unknown>) =>
  toAgentSession(
    { id: 'ses_1', workspace_id: 'w', workspace_name: 'w', status: 'running', title: 't', objective: 'o', created_ms: 1, last_activity_ms: 1,
      pending_permissions: [{ id: 'p1', action, resources, metadata }] } as unknown as ServerSession,
    null, 'owner', null,
  ).runtime!.pendingPermissions[0];

test('a change of several files shows every one of them', () => {
  const p = asks('edit', ['a.ts', 'b.ts'], { files: [{ file: 'a.ts', patch: '+aman' }, { file: 'b.ts', patch: '+BERBAHAYA' }, { file: 'c.ts' }] });
  assert.match(p.patch!, /a\.ts[\s\S]*\+aman[\s\S]*b\.ts[\s\S]*\+BERBAHAYA[\s\S]*c\.ts[\s\S]*tidak disertakan/);
  assert.equal(permissionBrief(p).summary, 'Perubahan: +2 baris, −0 baris');
});

test('a change whose content is not given is not one that was read on the card', () => {
  const edit = permissionBrief(asks('edit', ['a.ts'], {}));
  assert.deepEqual([edit.whole, edit.summary], [false, 'Runtime tidak menyertakan isi perubahan.']);
  const extra = asks('shell', ['ls'], { directory: '/etc' });
  assert.match(extra.extra!, /\/etc/);
  assert.equal(permissionBrief(extra).whole, false);
  // What only repeats the command adds nothing to read.
  assert.equal(permissionBrief(asks('shell', ['ls -l'], { command: 'ls -l' })).whole, true);
});
