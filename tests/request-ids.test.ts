import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ApiError, api } from '../src/lib/api';
import { RequestIds, commandErrorText } from '../src/lib/requestIds';

function counted() {
  let n = 0;
  return new RequestIds(() => `req-${(n += 1)}`);
}

async function attempt(ids: RequestIds, parts: unknown[], failure: ApiError | null, repeatable = false) {
  let used = '';
  await ids
    .run(
      parts,
      async (id) => {
        used = id;
        if (failure) throw failure;
      },
      repeatable,
    )
    .catch((err) => assert.equal(err, failure));
  return used;
}

test('a command whose answer was lost keeps its id until there is a definite answer', async () => {
  const ids = counted();
  const lost = new ApiError(0, 'NETWORK_ERROR', 'x');
  const unclear = new ApiError(502, 'COMMAND_UNCERTAIN', 'x');
  assert.equal(await attempt(ids, ['message', 's', 'a'], lost), 'req-1');
  assert.equal(await attempt(ids, ['message', 's', 'a'], unclear), 'req-1');
  assert.equal(await attempt(ids, ['message', 's', 'b'], null), 'req-2', 'another content, another command');
  assert.equal(await attempt(ids, ['message', 's', 'a'], null), 'req-1');
  assert.equal(await attempt(ids, ['message', 's', 'a'], null), 'req-3', 'answered: the next one is new');
  const refused = new ApiError(409, 'SESSION_BUSY', 'x');
  assert.equal(await attempt(ids, ['message', 's', 'c'], refused), 'req-4');
  assert.equal(await attempt(ids, ['message', 's', 'c'], null), 'req-5', 'refused: the next one is new');
  const neverRan = new ApiError(502, 'NOT_SPAWNED', 'x');
  assert.equal(await attempt(ids, ['message', 's', 'd'], neverRan), 'req-6');
  assert.equal(await attempt(ids, ['message', 's', 'd'], null), 'req-7', 'proven without effect: new');
});

test('an answer that is not about the command does not end it', async () => {
  const ids = counted();
  const lost = new ApiError(0, 'NETWORK_ERROR', 'x');
  assert.equal(await attempt(ids, ['create', 'w', 'p'], lost), 'req-1');
  for (const status of [401, 403, 408, 429]) {
    assert.equal(await attempt(ids, ['create', 'w', 'p'], new ApiError(status, 'X', 'x')), 'req-1');
  }
  assert.equal(await attempt(ids, ['create', 'w', 'p'], null), 'req-1', 'after the new login: the same command');
});

test('two simultaneous clicks are one command', async () => {
  const ids = counted();
  const used: string[] = [];
  const click = () => ids.run(['create', 'w', 'p'], async (id) => void used.push(id));
  await Promise.all([click(), click()]);
  assert.deepEqual(used, ['req-1', 'req-1']);
});

test('a stop can be repeated after any answer, and keeps its id after a lost one', async () => {
  const ids = counted();
  assert.equal(await attempt(ids, ['stop', 's'], new ApiError(0, 'NETWORK_ERROR', 'x'), true), 'req-1');
  assert.equal(await attempt(ids, ['stop', 's'], new ApiError(502, 'EXECUTOR_UNREACHABLE', 'x'), true), 'req-1');
  assert.equal(await attempt(ids, ['stop', 's'], null, true), 'req-2');
});

test('an uncertain command is never described as failed or done', () => {
  const text = commandErrorText(new ApiError(502, 'COMMAND_UNCERTAIN', 'x'), 'y');
  assert.match(text, /Belum bisa dipastikan/);
  assert.equal(commandErrorText(new ApiError(500, 'OTHER', 'pesan'), 'y'), 'pesan');
  assert.equal(commandErrorText('?', 'y'), 'y');
});

test('stop and permission reply name the command and the attempt they are for', async () => {
  const bodies: string[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (_url: string, init: RequestInit) => {
    bodies.push(String(init.body));
    return new Response('{}', { status: 200 });
  }) as typeof fetch;
  try {
    await api.cancelSession('ses-1', 'req-12345678', 'ses-1-a2');
    await api.replyPermission('ses-1', 'per_1', 'reject', 'ses-1-a2');
  } finally {
    globalThis.fetch = realFetch;
  }
  assert.deepEqual(JSON.parse(bodies[0]), { client_request_id: 'req-12345678', attempt_id: 'ses-1-a2' });
  assert.deepEqual(JSON.parse(bodies[1]), { decision: 'reject', attempt_id: 'ses-1-a2' });
});
