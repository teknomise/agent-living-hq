// G22 after E05 batch 1: 250 sessions on a deterministic fake runtime, real Chrome, the built UI.
const { open, sh, sleep } = require('./common.cjs');
const out = {};
const add = (k, v) => (out[k] = out[k] || []).push(v);
const stats = (a) => {
  const v = [...a].sort((x, y) => x - y), n = v.length;
  const p = (q) => { const k = (n - 1) * q / 100, lo = Math.floor(k), hi = Math.min(lo + 1, n - 1); return Math.round((v[lo] + (v[hi] - v[lo]) * (k - lo)) * 10) / 10; };
  return { n, min: p(0), p50: p(50), ...(n >= 20 ? { p95: p(95) } : {}), ...(n >= 100 ? { p99: p(99) } : {}), max: p(100) };
};
const SESSIONS = Number(process.env.SESSIONS || 250);

// CPU (percent of one core over the window) and memory of the three server processes.
const PROCS = ['surreal', 'agent-hq-server', 'agent-hq-executor'];
const sample = () => PROCS.map((name) => {
  const [ticks, rss] = sh(`p=$(pgrep -o -f '^/bin2/${name}'); awk '{print $14+$15}' /proc/$p/stat; awk '/VmRSS/{print $2}' /proc/$p/status`).split('\n');
  return { name, ticks: Number(ticks), rss_mb: Math.round(Number(rss) / 102.4) / 10 };
});
async function resources(seconds) {
  const a = sample(); const t0 = Date.now(); await sleep(seconds * 1000); const b = sample();
  const wall = (Date.now() - t0) / 1000;
  return Object.fromEntries(a.map((x, i) => [x.name, { cpu_percent_of_one_core: Math.round((b[i].ticks - x.ticks) / wall * 100) / 100, rss_mb: b[i].rss_mb }]));
}

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, ready, needs } = ui;
  const cdp = await ui.context.newCDPSession(page);
  await cdp.send('Performance.enable');
  const heap = async () => {
    await cdp.send('HeapProfiler.collectGarbage');
    const m = (await cdp.send('Performance.getMetrics')).metrics;
    const of = (n) => m.find((x) => x.name === n).value;
    return { js_heap_mb: Math.round(of('JSHeapUsedSize') / 104857.6) / 10, dom_nodes: of('Nodes') };
  };
  await ui.signIn();
  const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
  const ids = [];
  const make = async (prompt, tag) => (await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: tag })).body.id;
  const done = async (sid) => { for (let i = 0; i < 1500; i++) { if ((await api('GET', `/sessions/${sid}`)).body.status === 'completed') return; await sleep(40); } throw new Error('not completed ' + sid); };
  for (let i = 0; i < SESSIONS; i++) {
    const sid = await make(`Create B${i}.txt containing exactly OK_${i}.`, `e05-perf-${10000 + i}`);
    await done(sid); ids.push(sid);
  }
  const listed = (await api('GET', '/sessions')).body;
  console.log('seeded', listed.sessions.length, 'counts', JSON.stringify(listed.counts));

  let size = {};
  for (let i = 0; i < 200; i++) {
    const r = await api('GET', '/sessions');
    add('session_list_all_ms', r.ms); size.all = r.bytes;
    const p = await api('GET', '/sessions?limit=50');
    add('session_list_page50_ms', p.ms); size.page50 = p.bytes;
  }
  for (let i = 0; i < 40; i++) {
    const t0 = Date.now();
    await page.reload(); await ready();
    await page.getByText(`Sesi native: ${SESSIONS}`).waitFor({ timeout: 30000 });
    add('reload_to_state_shown_ms', Date.now() - t0);
  }
  const before = await heap();
  await page.getByRole('tab', { name: /Communication/ }).first().click();
  await page.locator('aside').getByText('Session ' + ids[ids.length - 1].slice(0, 8), { exact: false }).first().click();
  const tabs = [['Multi-Agent', /Multi-Agent/], ['Office', /Office/], ['Communication', /Communication/]];
  for (let i = 0; i < 45; i++) {
    const [name, re] = tabs[i % 3];
    const ms = await page.evaluate(async (label) => {
      const tab = [...document.querySelectorAll('[role=tab]')].find((t) => t.textContent.includes(label));
      const t0 = performance.now(); tab.click();
      // Two frames: the new mode is laid out and painted.
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      return performance.now() - t0;
    }, name);
    add('mode_switch_ms', ms);
  }
  for (let i = 0; i < 40; i++) {
    const t0 = Date.now();
    await page.evaluate(() => window.__sockets.at(-1).close());
    await page.getByText('DATA LAMA').first().waitFor({ timeout: 5000 }).catch(() => {});
    await ui.until('live', () => page.evaluate(() => window.__sockets.at(-1).readyState === 1 && !document.body.innerText.includes('DATA LAMA')), 30000, 10);
    add('stream_reconnect_ms', Date.now() - t0);
  }
  for (let i = 0; i < 40; i++) {
    const marked = await page.evaluate(() => window.__needs.length);
    const sid = await make(`ASK Create C${i}.txt containing exactly OK_${i}.`, `e05-ask-${1000 + i}`);
    await needs(1);
    const item = (await api('GET', '/attention')).body.items.find((x) => x.session_id === sid && x.active);
    const shown = await page.evaluate((from) => window.__needs.slice(from).find((x) => x.n === 1).at, marked);
    add('attention_recorded_to_shown_in_browser_ms', shown - item.created_ms);
    if (i === 0) await page.getByRole('button', { name: /^Needs you/ }).first().click();
    else await page.getByRole('button', { name: /^Needs you/ }).first().click();
    const clicked = await page.evaluate(() => window.__needs.length);
    const t0 = await page.evaluate(() => Date.now());
    await page.locator(`[data-attention-id="${item.id}"]`).getByRole('button', { name: 'Izinkan sekali' }).first().click();
    await needs(0);
    const cleared = await page.evaluate((from) => window.__needs.slice(from).find((x) => x.n === 0).at, clicked);
    add('decision_click_to_cleared_in_browser_ms', cleared - t0);
    const over = (await api('GET', `/attention/${item.id}`)).body;
    add('decision_confirmed_to_shown_in_browser_ms', cleared - over.resolved_ms);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Close Attention Center' }).click({ timeout: 2000 }).catch(() => {});
    await done(sid);
    await sleep(137 * (i % 7));
  }
  const after = await heap();
  await sleep(10000);
  const idle = await resources(60);
  await page.close();
  await sleep(10000);
  const idleClosed = await resources(30);
  console.log('E05-PERF ' + JSON.stringify({
    sessions: SESSIONS + 40, page_errors: ui.errors.length, response_bytes: size,
    summary: Object.fromEntries(Object.entries(out).map(([k, v]) => [k, stats(v)])),
    browser: { before, after },
    idle_with_one_browser: idle, idle_without_browser: idleClosed,
  }));
  await ui.browser.close();
})().catch((e) => { console.log('E05-ERROR', String(e).slice(0, 800)); process.exit(1); });
