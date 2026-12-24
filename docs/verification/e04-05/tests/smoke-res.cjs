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
    const res = async () => (await api('GET', '/resources')).body;
    // Straight from the kernel, by another way than the Executor: memory and threads of the runtime's processes.
    const kernel = () => JSON.parse(sh(`python3 -c '
import os, json
t = {}
for p in os.listdir("/proc"):
    if p.isdigit():
        try:
            f = open("/proc/" + p + "/stat").read().rsplit(")", 1)[1].split(); t[int(p)] = (int(f[1]), int(f[21]) * 4096, int(f[17]), open("/proc/" + p + "/cmdline").read())
        except OSError: pass
root = [p for p, x in t.items() if x[3].startswith("/bin2/opencode")]
own = set(root)
while True:
    more = {p for p, x in t.items() if x[0] in own} - own
    if not more: break
    own |= more
print(json.dumps({"memory": sum(t[p][1] for p in own), "pids": sum(t[p][2] for p in own), "processes": len(own)}))
'`));
    let r = await res();
    const mem = r.capacity.memory_bytes, cg = Number(sh('cat /sys/fs/cgroup/memory.max'));
    check('effective capacity is the limit, not the machine', mem.effective === cg && mem.host > cg && r.capacity.cpu_milli.effective === 4000 && r.capacity.pids.effective === 1024, JSON.stringify(r.capacity));
    check('nothing is held yet', r.slots.held === 0 && r.reserved.memory_bytes === 0 && r.admission.decision === 'admitted', JSON.stringify(r.policy));
    await page.reload(); await page.waitForSelector('select[aria-label=Workspace]');
    await page.selectOption('select[aria-label=Workspace]', w1); await sleep(1500);
    await page.getByRole('tab', { name: /Communication/ }).first().click(); await sleep(2500);
    const line = await page.locator('[aria-label="Kapasitas server"]').innerText().catch(() => '');
    check('the page shows the room before a start', /Slot terpakai 0\/1/.test(line) && /belum diterapkan kernel/.test(line), line);
    const made = await api('POST', '/sessions', { workspace_id: w1, prompt: tool(171), client_request_id: 'smoke-res-first' });
    const sid = made.body.id;
    let d = await until('tool', sid, () => sleepers(171) !== '');
    await sleep(6000);
    d = (await api('GET', `/sessions/${sid}`)).body;
    const u = d.resources.usage, k = kernel(); r = await res();
    check('usage agrees with the kernel', Math.abs(u.memory_bytes - k.memory) < 0.35 * k.memory && Math.abs(u.pids - k.pids) <= 12 && u.processes >= 2 && u.cpu_milli !== null, JSON.stringify({ usage: u, kernel: k }));
    check('reservation is not usage', d.resources.reservation.state === 'held' && r.reserved.memory_bytes === r.policy.attempt[1] && r.used_by_executions.memory_bytes === r.executions[0].resources.usage.memory_bytes && r.reserved.memory_bytes !== u.memory_bytes, JSON.stringify({ reserved: r.reserved, used: r.used_by_executions, slots: r.slots }));
    check('limits and containment are not called better than they are', u.limits_enforced === false && r.enforcement.state === 'not_enforced' && r.containment === 'DEGRADED', JSON.stringify(r.enforcement));
    const no = await api('POST', '/sessions', { workspace_id: w2, prompt: 'Say hi', client_request_id: 'smoke-res-busy' });
    check('a second one is refused, with the reason', no.status === 409 && no.body.reason === 'EXECUTION_SLOT_EXHAUSTED' && spawns() === 1, JSON.stringify(no.body.admission));
    await page.reload(); await page.waitForSelector('select[aria-label=Workspace]');
    await page.getByRole('tab', { name: /Communication/ }).first().click(); await sleep(3500);
    await page.getByText('Session', { exact: true }).last().click(); await sleep(3000);
    const t = await text(), at = t.search(/cpu dipakai/i);
    check('the inspector shows usage, reservation and limit', /Memori dipakai\s+\d+ MiB/.test(t) && /Reservasi\s+ditahan/.test(t) && /belum diterapkan/.test(t), t.slice(at, at + 220).replace(/\n/g, ' '));
    await page.screenshot({ path: process.env.SP + '/smoke/resources.png' });
    const stop = await api('POST', `/sessions/${sid}/cancel`, {});
    r = await res(); d = (await api('GET', `/sessions/${sid}`)).body;
    check('a proven end gives it back', stop.body.status === 'cancelled' && r.slots.held === 0 && r.reserved.memory_bytes === 0 && d.resources.reservation.state === 'released' && d.resources.freshness === 'final' && !runtime(), JSON.stringify(d.resources.usage));
    check('no page errors', errors.length === 0, errors.join(' | '));
  } catch (e) { check('script', false, String(e).slice(0, 900)); }
  await b.close();
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
