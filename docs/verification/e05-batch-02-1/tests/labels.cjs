// Batch 2.2: the names under the characters, measured on the screen. Fixture data.
// usage: npm run build && NODE_PATH=<with playwright-core> node labels.cjs
const h = require('./harness.cjs');
const { sleep, crowd, queued, office } = h;
let bad = 0;
const check = (n, ok, d = '') => { if (!ok) bad++; console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${n}${d ? ' - ' + d : ''}`); };

const measure = (page) => page.evaluate(() => {
  const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom }; };
  const cross = (a, b) => Math.min(a.r, b.r) - Math.max(a.l, b.l) > 0.5 && Math.min(a.b, b.b) - Math.max(a.t, b.t) > 0.5;
  const names = [...document.querySelectorAll('[data-name]')].map((e) => {
    const text = e.querySelector('text');
    const scale = text.getScreenCTM().a;
    return { id: e.getAttribute('data-name'), plate: box(e.querySelector('rect')), words: box(text), px: Number(text.getAttribute('font-size')) * scale, text: text.textContent };
  });
  // What a plate may not cover: another plate, another character's body, a status or attention mark,
  // the +N badge.
  const bodies = [...document.querySelectorAll('[data-character]')].map((e) => ({ id: e.dataset.character, at: box(e.querySelector('g')) }));
  const marks = [...document.querySelectorAll('[data-attention], [data-overflow]')].map(box);
  const hit = [];
  for (const n of names) {
    for (const o of names) if (o.id > n.id && cross(n.plate, o.plate)) hit.push(`plate ${n.text}/${o.text}`);
    for (const c of bodies) if (c.id !== n.id && cross(n.plate, c.at)) hit.push(`body ${n.text}`);
    for (const m of marks) if (cross(n.plate, m)) hit.push(`mark ${n.text}`);
  }
  return {
    n: names.length,
    px: Math.round(Math.min(...names.map((x) => x.px)) * 10) / 10,
    spill: names.filter((x) => x.words.l < x.plate.l - 1 || x.words.r > x.plate.r + 1).map((x) => x.text),
    hit,
    full: names.filter((x) => x.text.startsWith('OpenCode')).length,
  };
});

(async () => {
  const server = h.serve();
  const browser = await h.chrome();
  try {
    await sleep(2000);
    const ui = await office(browser);
    const { page, show } = ui;
    await ui.start(crowd(1));
    for (const [w, hh] of [[1440, 900], [1280, 800]]) {
      await page.setViewportSize({ width: w, height: hh });
      for (const [what, all] of [['1', crowd(1)], ['10', crowd(10)], ['50', crowd(50)], ['40 waiting', Array.from({ length: 40 }, (_, k) => queued(k + 1))]]) {
        show(all);
        await sleep(700);
        await page.waitForFunction(() => [...document.querySelectorAll('.hq-walker')].every((e) => !e.dataset.walking), null, { timeout: 30000 });
        await sleep(300);
        const m = await measure(page);
        const at = `${w}x${hh} ${what}`;
        check(`${at}: letters at least 10 px`, m.px >= 9.9, `${m.px}px of ${m.n}, ${m.full} in full`);
        check(`${at}: no plate over a plate, body or mark`, m.hit.length === 0, m.hit.slice(0, 6).join(' | '));
        check(`${at}: every name is inside its plate`, m.spill.length === 0, m.spill.join(' | '));
      }
    }
    check('no page errors', ui.errors.length === 0, ui.errors.join(' | '));
  } catch (e) {
    check('script', false, String(e).slice(0, 700));
  } finally {
    await browser.close();
    server.kill();
  }
  console.log(`NOT-OK ${bad}`);
  process.exit(bad ? 1 : 0);
})();
