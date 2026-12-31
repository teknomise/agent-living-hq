// Batch 2.1: frames of characters walking between rooms, on fixture data, for the recording.
// usage: npm run build && NODE_PATH=<with playwright-core> SHOTS=<dir> node record.cjs && python3 -I webp.py <dir>/walk <out.webp>
const fs = require('fs');
const h = require('./harness.cjs');
const { OUT, sleep, session, queued, tool, life, attempt, office } = h;

(async () => {
  const server = h.serve();
  const browser = await h.chrome();
  const frames = `${OUT}/walk`;
  fs.mkdirSync(frames, { recursive: true });
  try {
    await sleep(2000);
    const ui = await office(browser, { viewport: { width: 1280, height: 800 } });
    const { page, show } = ui;
    await ui.start([queued(1), queued(2), queued(3)]);
    await sleep(2500);
    let n = 0;
    const clip = await page.locator('image[href="/assets/office-floorplan-standby.png"]').first().boundingBox();
    // The times are kept, so that the recording plays at the speed it happened.
    const times = [];
    const film = async (ms) => {
      const end = Date.now() + ms;
      while (Date.now() < end) {
        times.push(Date.now());
        await page.screenshot({ path: `${frames}/${String(n++).padStart(5, '0')}.jpg`, type: 'jpeg', quality: 80, clip });
      }
    };
    await film(1000);
    // The first leaves the queue and goes up to a desk.
    show([session(1, { activity: tool('writing') }), queued(2), queued(3)]);
    await film(4500);
    // It reads for long enough to be moved to research; the second starts.
    show([session(1, { activity: tool('reading') }), session(2, { activity: tool('command') }), queued(3)]);
    await film(10000);
    // The first is done and goes to rest.
    show([session(1, { status: 'completed', attempt: attempt('c1', 'COMPLETED'), lifecycle: life('ended') }), session(2, { activity: tool('command') }), queued(3)]);
    await film(6000);
    fs.writeFileSync(`${frames}/times.json`, JSON.stringify(times));
    console.log(`frames ${n}, page errors: ${ui.errors.join(' | ') || 'none'}`);
  } catch (e) {
    console.log('NOT-OK script ' + String(e).slice(0, 500));
    process.exitCode = 1;
  } finally {
    await browser.close();
    server.kill();
  }
})();
