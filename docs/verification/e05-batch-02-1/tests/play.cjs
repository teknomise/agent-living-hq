// Batch 2.2: proof that the recording plays: Chrome loads it, it has a length, time moves and the
// picture changes. usage: NODE_PATH=<with playwright-core> node play.cjs <file.mp4>
const fs = require('fs');
const { chromium } = require('playwright-core');

(async () => {
  const data = fs.readFileSync(process.argv[2]).toString('base64');
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox', '--autoplay-policy=no-user-gesture-required'] });
  try {
    const page = await browser.newPage();
    await page.setContent(`<video muted src="data:video/mp4;base64,${data}"></video>`);
    const got = await page.evaluate(async () => {
      const v = document.querySelector('video');
      await new Promise((ok, no) => { v.onloadeddata = ok; v.onerror = () => no(new Error('cannot load')); if (v.readyState >= 2) ok(); });
      const c = document.createElement('canvas');
      c.width = v.videoWidth; c.height = v.videoHeight;
      const pixels = () => { c.getContext('2d').drawImage(v, 0, 0); return c.toDataURL(); };
      const seek = (t) => new Promise((ok) => { v.onseeked = ok; v.currentTime = t; });
      const seen = new Set();
      for (const part of [0.05, 0.2, 0.4, 0.6, 0.8]) { await seek(v.duration * part); seen.add(pixels()); }
      await seek(0);
      await v.play();
      await new Promise((ok) => setTimeout(ok, 2000));
      return { seconds: Math.round(v.duration * 10) / 10, size: `${v.videoWidth}x${v.videoHeight}`, played: Math.round(v.currentTime * 10) / 10, pictures: seen.size };
    });
    const ok = got.seconds > 10 && got.played > 1 && got.pictures >= 3;
    console.log(`${ok ? 'PASS' : 'NOT-OK'}  the recording plays - ${JSON.stringify(got)}`);
    process.exitCode = ok ? 0 : 1;
  } finally {
    await browser.close();
  }
})();
