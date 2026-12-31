// The same views of the Communication workspace before and after the change, on fixture data.
// usage: npm run build && NODE_PATH=<with playwright-core> SHOTS=<dir> node shots.cjs
const c = require('./comms-harness.cjs');

const SIZES = [[1440, 900], [1280, 800], [768, 1024], [390, 844]];
const VIEWS = ['finished', 'running', 'asking', 'failed', 'unsure', 'waiting', 'longTalk', 'broken'];

(async () => {
  const server = c.serve();
  const browser = await c.chrome();
  try {
    await c.sleep(2000);
    for (const [width, height] of SIZES) {
      for (const view of VIEWS) {
        // The narrow sizes only need the main views.
        if (width < 1280 && !['finished', 'asking', 'failed'].includes(view)) continue;
        const state = c.fixtures();
        const ui = await c.comms(browser, { viewport: { width, height }, state });
        const id = state.all[view].summary.id;
        await ui.context.addInitScript((sessionId) => {
          window.sessionStorage.setItem('ahq.ui.v1', JSON.stringify({ tab: 'communication', sessionId }));
        }, id);
        await ui.start();
        await c.sleep(900);
        await ui.page.screenshot({ path: `${c.OUT}/${view}-${width}x${height}.png` });
        console.log(view, width, ui.errors.length ? 'PAGE ERRORS' : 'ok');
        await ui.context.close();
      }
    }
  } finally {
    await browser.close();
    server.kill();
  }
})();
