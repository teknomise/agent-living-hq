// Batch 2.2: every serious or critical finding of axe on the three workspace modes, at the widths where
// the HUD changes its labels. Fixture data.
// usage: npm run build && NODE_PATH=<with playwright-core and axe-core> node a11y.cjs
const h = require('./harness.cjs');
const { sleep, session, queued, tool, life, item, office } = h;
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };
const RULE = 'label-content-name-mismatch';

(async () => {
  const server = h.serve();
  const browser = await h.chrome();
  try {
    await sleep(2000);
    const asking = session(1, { lifecycle: life('waiting_permission'), activity: tool('writing'), attention: [{ id: 'att_p', kind: 'permission', state: 'OPEN' }] });
    for (const width of [390, 768, 1024, 1280, 1440, 1920]) {
      const ui = await office(browser, { viewport: { width, height: 900 } });
      await ui.start([asking, queued(2)], [item(asking)]);
      await sleep(1200);
      await ui.page.addScriptTag({ path: require.resolve('axe-core/axe.min.js') });
      const found = await ui.page.evaluate(async () => (await window.axe.run(document, { resultTypes: ['violations'] })).violations
        .flatMap((v) => v.nodes.map((n) => ({ rule: v.id, impact: v.impact, node: n.target.join(' '), html: n.html.slice(0, 120) }))));
      // The rule asked for, and whatever else axe holds to be serious, reported by name.
      const mismatch = found.filter((f) => f.rule === RULE);
      check(`${width}: every accessible name holds the text that is seen`, mismatch.length === 0, mismatch.map((f) => f.html).join(' | '));
      const other = found.filter((f) => f.rule !== RULE && (f.impact === 'serious' || f.impact === 'critical'));
      console.log(`OTHER ${width} ${JSON.stringify(other.map((f) => [f.rule, f.node]))}`);
      await ui.context.close();
    }
  } catch (e) {
    check('script', false, String(e).slice(0, 700));
  } finally {
    await browser.close();
    server.kill();
  }
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
