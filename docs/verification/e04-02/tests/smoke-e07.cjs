// AHQ-E04.02: limited smoke test. Real Chrome -> UI build -> Control Plane -> Executor -> REAL OpenCode
// (empty HOME, free route): start, wait, run, stop, hang, restart, crash, shutdown, loss of the Executor.
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const C = 'ahq-e07-smoke';
const sh = (cmd) => execFileSync('docker', ['exec', C, 'sh', '-c', cmd], { encoding: 'utf8' }).trim();
const later = (f) => execFileSync('docker', ['exec', '-d', C, 'bash', f]);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const pids = (p) => sh(`pgrep -f '${p}' || true`).split('\n').filter(Boolean);
const executor = () => sh("pgrep -x agent-hq-execut || true");
const runtime = () => sh("pgrep -f '^/bin2/opencode serve' || true").split('\n')[0];
const sleepers = (n) => sh(`pgrep -f '^sleep ${n}' || true`);
(async () => {
  const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const page = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
  const errors = []; page.on('pageerror', (e) => errors.push(String(e)));
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    try {
      const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
      return { status: r.status, body: await r.json().catch(() => null) };
    } catch { return { status: 0, body: null }; }
  }, [m, p, body]);
  const seen = [];
  const until = async (what, sid, done, ms = 150000) => {
    let d;
    for (const t0 = Date.now(); Date.now() - t0 < ms;) {
      const r = await api('GET', `/sessions/${sid}`); d = r.body;
      if (r.status === 200) {
        const s = d.lifecycle.runtime_state; if (seen.at(-1) !== s) seen.push(s);
        if (await done(d.lifecycle, d)) return d;
        const p = (d.pending_permissions || [])[0];
        if (p) await api('POST', `/sessions/${sid}/permissions/${p.id}/reply`, { decision: 'once', attempt_id: p.attempt_id });
      }
      await sleep(250);
    }
    throw new Error(`timeout ${what}: ${JSON.stringify(d && [d.status, d.lifecycle])}`);
  };
  let n = 0;
  const say = (sid, prompt) => api('POST', `/sessions/${sid}/messages`, { prompt, client_request_id: `smoke-e07-${++n}` });
  const tool = (s) => `Use the shell tool to run exactly this command and nothing else: sleep ${s}`;
  const spawns = () => Number(sh('cat /work/state/spawn-count.txt'));
  const text = () => page.locator('body').innerText();
  try {
    await page.goto('http://127.0.0.1:3917/');
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
    const w1 = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
    const w2 = (await api('POST', '/workspaces', { name: 'e07-other' })).body.id;
    const made = await api('POST', '/sessions', { workspace_id: w1, prompt: 'Create E07.txt containing exactly E07_OK. Do not modify any other file.', client_request_id: 'smoke-e07-first' });
    const sid = made.body.id;
    let d = await until('first', sid, (l) => l.runtime_state === 'ended');
    check('T01 start to proven end', d.status === 'completed' && d.lifecycle.termination.state === 'verified' && sh('cat /work/ws/e07-ws/E07.txt') === 'E07_OK' && !runtime(), seen.join(' > '));
    check('containment is stated as it is', d.lifecycle.containment.level === 'DEGRADED', JSON.stringify(d.lifecycle.containment));

    await say(sid, tool(171));
    d = await until('tool', sid, () => sleepers(171) !== '');
    const busy = await api('POST', '/sessions', { workspace_id: w2, prompt: 'Say hi', client_request_id: 'smoke-e07-busy' });
    check('a second native execution is refused', busy.status === 409 && busy.body.error_code === 'RUNTIME_BUSY' && pids('^/bin2/opencode serve').length === 1, `${busy.status}`);
    await page.reload(); await page.waitForSelector('select[aria-label=Workspace]');
    await page.getByRole('tab', { name: /Communication/ }).first().click(); await sleep(1500);
    const ex = executor(); sh(`kill -STOP ${ex}`);
    d = await until('hang', sid, (l) => l.executor.state === 'unresponsive' && l.failure?.code === 'EXECUTOR_UNRESPONSIVE');
    await sleep(3500);
    check('T06 a hanging Executor is shown, nothing has ended', d.lifecycle.runtime_liveness === 'unverifiable' && (await text()).includes('Executor hidup tetapi tidak merespons') && await page.getByRole('button', { name: 'Stop', exact: true }).isDisabled());
    sh(`kill -CONT ${ex}`);
    d = await until('back', sid, (l) => l.executor.state === 'responsive' && l.failure === null && l.runtime_state === 'running');
    check('T07 it comes back by itself', sleepers(171) !== '');
    sh('pkill -KILL -x agent-hq-server'); later('/work/cp.sh');
    d = await until('control plane', sid, (l) => l.runtime_state === 'running');
    check('T05 the runtime outlives a Control Plane restart', sleepers(171) !== '' && spawns() === 2);
    const t0 = Date.now();
    const stop = await api('POST', `/sessions/${sid}/cancel`, {});
    check('T11 stop', stop.body.status === 'cancelled' && stop.body.lifecycle.termination.state === 'verified' && sleepers(171) === '' && !runtime(), `${Date.now() - t0} ms forced=${stop.body.lifecycle.termination.forced}`);

    await say(sid, tool(172));
    await until('tool 2', sid, () => sleepers(172) !== '');
    sh(`kill -KILL ${runtime()}`);
    d = await until('crash', sid, (l) => l.failure !== null);
    const first = `${d.status} ${d.lifecycle.failure.code}`;
    if (d.lifecycle.failure.code === 'RUNTIME_END_UNVERIFIED') { check('the tool is really still there', sleepers(172) !== ''); sh('pkill -x sleep || true'); }
    d = await until('crash settled', sid, (l) => l.runtime_state === 'ended');
    check('T02 a crash with a tool at work', d.status === 'failed' && d.lifecycle.failure.code === 'RUNTIME_CRASHED' && sleepers(172) === '', `${first} -> ${d.status} ${d.lifecycle.failure.code}`);

    await say(sid, tool(173));
    await until('tool 3', sid, () => sleepers(173) !== '');
    sh(`kill -TERM ${executor()}`);
    for (let i = 0; i < 90 && executor(); i++) await sleep(500);
    check('the Executor ends within its bound', !executor() && !runtime());
    later('/work/ex.sh');
    d = await until('shutdown', sid, (l) => l.executor.state === 'responsive' && l.runtime_state === 'ended', 30000);
    check('an orderly shutdown is handed on', d.lifecycle.failure.code === 'EXECUTOR_SHUTDOWN' && d.lifecycle.termination.state === 'verified', `${d.status} ${d.lifecycle.failure.code}`);

    const other = await api('POST', '/sessions', { workspace_id: w2, prompt: tool(174), client_request_id: 'smoke-e07-kill' });
    const sid2 = other.body.id;
    await until('tool 4', sid2, () => sleepers(174) !== '');
    const count = spawns(), before = (await api('GET', '/executor/status')).body.instance_id;
    sh(`kill -KILL ${executor()}`);
    d = await until('gone', sid2, (l) => l.executor.state === 'disconnected' && l.failure?.code === 'EXECUTOR_DISCONNECTED');
    check('T03 a killed Executor ends nothing', d.identity.new_execution_blocked && d.lifecycle.runtime_state === 'unverified' || d.lifecycle.runtime_state === 'running', d.status);
    later('/work/ex.sh');
    d = await until('replaced', sid2, (l) => l.failure?.code === 'EXECUTOR_REPLACED');
    await sleep(3000);
    check('T04/T17 the new Executor is another one and starts nothing', d.lifecycle.executor.instance_id !== before && spawns() === count && d.identity.new_execution_blocked, `survivors=${JSON.stringify(d.lifecycle.survivors)}`);
    check('no page errors', errors.length === 0, errors.join(' | '));
  } catch (e) { check('script', false, String(e).slice(0, 900)); }
  await b.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
