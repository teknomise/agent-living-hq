// G22 baseline, browser side: real Chrome against the built UI, the Control Plane and Executor of
// this tree, and a deterministic fake runtime. 120 finished sessions are on the list.
const { chromium } = require('playwright-core');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const URL = 'http://127.0.0.1:3919/';
const out = {};
const add = (k, v) => (out[k] = out[k] || []).push(v);
const stats = (a) => {
  const v = [...a].sort((x, y) => x - y), n = v.length;
  const p = (q) => { const k = (n - 1) * q / 100, lo = Math.floor(k), hi = Math.min(lo + 1, n - 1); return Math.round((v[lo] + (v[hi] - v[lo]) * (k - lo)) * 10) / 10; };
  return { n, min: p(0), p50: p(50), ...(n >= 20 ? { p95: p(95) } : {}), ...(n >= 100 ? { p99: p(99) } : {}), max: p(100) };
};
(async () => {
  const b = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const page = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
  const errors = []; page.on('pageerror', (e) => errors.push(String(e)));
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    return { status: r.status, body: await r.json().catch(() => null) };
  }, [m, p, body]);
  const ready = () => page.waitForSelector('select[aria-label=Workspace]', { timeout: 30000 });
  await page.goto(URL);
  await page.fill('input[autocomplete=username]', 'owner');
  await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
  await page.click('button[type=submit]');
  await ready();
  const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
  const ids = [];
  const make = async (prompt, tag) => (await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: tag })).body.id;
  const done = async (sid) => { for (let i = 0; i < 1500; i++) { if ((await api('GET', `/sessions/${sid}`)).body.status === 'completed') return; await sleep(40); } throw new Error('not completed ' + sid); };
  for (let i = 0; i < 120; i++) {
    const sid = await make(`Create B${i}.txt containing exactly OK_${i}.`, `g22-web-${1000 + i}`);
    await done(sid); ids.push(sid);
  }
  for (let i = 0; i < 40; i++) {
    const t0 = Date.now();
    await page.reload(); await ready();
    add('page_reload_to_usable_ms', Date.now() - t0);
    await page.getByRole('tab', { name: /Communication/ }).first().click();
    const sid = ids[ids.length - 1 - i];
    const t1 = Date.now();
    await page.locator('aside').getByText('Session ' + sid.slice(0, 8), { exact: false }).first().waitFor({ timeout: 30000 });
    add('session_list_shown_after_mode_switch_ms', Date.now() - t1);
    const t2 = Date.now();
    await page.locator('aside').getByText('Session ' + sid.slice(0, 8), { exact: false }).first().click();
    await page.getByText(`done B${119 - i}.txt`).first().waitFor({ timeout: 30000 });
    add('session_transcript_shown_after_click_ms', Date.now() - t2);
  }
  for (let i = 0; i < 25; i++) {
    const sid = await make(`ASK Create C${i}.txt containing exactly OK_${i}.`, `g22-webask-${1000 + i}`);
    await page.locator('[aria-label="Needs you (1 unresolved)"]').first().waitFor({ timeout: 30000 });
    const shown = Date.now();
    const item = (await api('GET', '/attention')).body.items.find((x) => x.session_id === sid && x.active);
    add('attention_recorded_to_shown_in_browser_ms', shown - item.created_ms);
    const rid = (await api('GET', `/sessions/${sid}`)).body.pending_permissions[0].id;
    const t0 = Date.now();
    await api('POST', `/sessions/${sid}/permissions/${rid}/reply`, { decision: 'once' });
    await page.locator('[aria-label="Needs you (0 unresolved)"]').first().waitFor({ timeout: 30000 });
    add('attention_cleared_in_browser_after_answer_ms', Date.now() - t0);
    await done(sid);
    await sleep(137 * (i % 7));
  }
  const summary = Object.fromEntries(Object.entries(out).map(([k, v]) => [k, stats(v)]));
  console.log('G22-WEB ' + JSON.stringify({ sessions_on_list: ids.length, page_errors: errors.length, summary }));
  await b.close();
})().catch((e) => { console.log('G22-ERROR', String(e).slice(0, 800)); process.exit(1); });
