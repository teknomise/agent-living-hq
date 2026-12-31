// What the real runtime reports for a shell tool and for a refused permission (no UI involved).
const { open, sleep } = require('../../e05-batch-02-1/tests/common.cjs');

(async () => {
  const ui = await open({ width: 1280, height: 800 }, 1);
  const { api, until, signIn } = ui;
  await signIn();
  const ws = (await api('GET', '/workspaces')).body;
  const list = ws.workspaces ?? ws;
  const wid = list[0]?.id ?? (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
  const get = async (sid) => (await api('GET', `/sessions/${sid}`)).body;
  const events = (a) => String(a.output ?? '').split('\n').filter((l) => /session\.tool\.|permission\.|interrupted|failed/.test(l));
  const run = async (prompt, decision, key) => {
    const made = (await api('POST', '/sessions', { workspace_id: wid, prompt, client_request_id: key })).body;
    const done = await until('end', async () => {
      const s = await get(made.id);
      for (const p of s.pending_permissions ?? []) {
        console.log('ASKED', JSON.stringify(p).slice(0, 500));
        await api('POST', `/sessions/${made.id}/permissions/${p.id}/reply`, { decision, attempt_id: p.attempt_id });
      }
      return s.attempts?.at(-1)?.terminal ? s : null;
    }, 180000, 500);
    const a = done.attempts.at(-1);
    console.log('PHASE', a.phase, 'ended_by', a.report?.ended_by);
    for (const l of events(a)) console.log(l.slice(0, 500));
    await sleep(1000);
  };
  await run('Use your shell tool to run exactly: echo AHQ_PROBE. Then answer DONE.', 'once', 'probe-shell-0001');
  await run('Create a file named probe.txt containing exactly PROBE.', 'reject', 'probe-reject-0001');
  await ui.browser.close();
})().catch((e) => { console.error(e); process.exit(1); });
