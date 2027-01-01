// Batch 4.2: how often the page asks for one session while it runs and nothing happens to it. Real
// Control Plane and Executor, deterministic runtime.
// usage: SP=<scratch> [DIST=<built UI>] ../../e05-batch-03-3/tests/run.sh fake ../../e05-batch-04-2/tests/loop.cjs
const { open, sleep } = require('../../e05-batch-02-1/tests/common.cjs');

(async () => {
  const ui = await open({ width: 1440, height: 900 }, 1);
  const { page, api, ready } = ui;
  await ui.signIn();
  const w = (await api('POST', '/workspaces', { name: 'e07-ws' })).body.id;
  await page.reload(); await ready();
  await page.selectOption('select[aria-label=Workspace]', w);
  let bad = 0;
  for (const [name, prompt] of [['running', 'HOLD loop'], ['one permission', 'ASK Create a.txt containing exactly A.'], ['two permissions', 'ASK PAIR Create b.txt containing exactly B.']]) {
    const id = (await api('POST', '/sessions', { workspace_id: w, prompt, client_request_id: `e0542-loop-${name.replace(/ /g, '-')}` })).body.id;
    for (const view of ['Comms', 'Multi']) {
      await page.evaluate(([v]) => localStorage.setItem('ahq.multi.v1.owner', v), [JSON.stringify({ mode: 'split', slots: [id, null, null, null], active: 0, ratio: 0.5 })]);
      await page.reload(); await ready();
      await page.getByRole('tab', { name: new RegExp(view) }).first().click();
      if (view === 'Comms') await page.locator(`[data-session-row="${id}"]`).click();
      await sleep(4000);
      let asked = 0;
      const count = (r) => { if (r.method() === 'GET' && r.url().endsWith(`/api/sessions/${id}`)) asked++; };
      page.on('request', count);
      await sleep(10_000);
      page.off('request', count);
      const cards = await page.locator('[data-request-id]').count();
      console.log(`LOOP ${view} ${name}: ${asked} requests in 10 s, ${cards} cards`);
      if (asked > 4) bad++;
    }
    await api('POST', `/sessions/${id}/cancel`, {});
    await sleep(3000);
  }
  await ui.browser.close();
  console.log(`LOOP-RESULT over the bound: ${bad}`);
})();
