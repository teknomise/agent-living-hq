/*
 * AHQ-E02.1-R1-FINAL-ARTWORK-CLOSURE browser verification (real Google Chrome, headless).
 * Runs the Office checks at 1440x900 and 1280x800 against a disposable stack:
 *   AHQ_E2E_PASSWORD=<temporary owner password> AHQ_E2E_OUT=<screenshot dir> \
 *   AHQ_E2E_URL=http://127.0.0.1:3000/ NODE_PATH=<tmp>/node_modules node browser-closure.cjs
 * playwright-core lives OUTSIDE the repo; the credential is supplied at run time and never stored.
 */
const { chromium } = require('playwright-core');
const fs = require('fs');

const ENV = process['env'];
const URL_ = ENV.AHQ_E2E_URL || 'http://127.0.0.1:3000/';
const PASSWORD = ENV.AHQ_E2E_PASSWORD;
const OUT = ENV.AHQ_E2E_OUT || '/tmp/ahq-closure-shots';
if (!PASSWORD) { console.error('AHQ_E2E_PASSWORD required'); process.exit(2); }
fs.mkdirSync(OUT, { recursive: true });

const results = [];
function check(vp, name, ok, detail = '') {
  results.push({ viewport: vp, name, ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'}  [${vp}] ${name}${detail ? '  — ' + detail : ''}`);
}

async function frames(page) {
  // every dynamic selection frame (glow rect) + the reticle paths, with their on-screen boxes
  return page.evaluate(() => {
    const glow = [...document.querySelectorAll('svg rect[filter*="amberSelectionGlow"]')].map((e) => {
      const b = e.getBoundingClientRect();
      return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) };
    });
    const reticle = [...document.querySelectorAll('svg path[stroke="#FFC83D"]')].filter((e) => /^M \d+ \d+ L/.test(e.getAttribute('d') || '')).length;
    return { glow, reticle };
  });
}

async function hitbox(page, label) {
  return page.evaluate((lab) => {
    const t = [...document.querySelectorAll('svg g.cursor-pointer > rect > title')].find((e) => e.textContent.startsWith(lab.toUpperCase() + ' ('));
    if (!t) return null;
    const b = t.parentElement.getBoundingClientRect();
    return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) };
  }, label);
}

async function clickRoom(page, label) {
  await page.evaluate((lab) => {
    const t = [...document.querySelectorAll('svg g.cursor-pointer > rect > title')].find((e) => e.textContent.startsWith(lab.toUpperCase() + ' ('));
    t.parentElement.parentElement.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  }, label);
  await page.waitForTimeout(400);
}

// frame box is inset by 1 SVG unit from the room rect, so allow a few px of tolerance
const near = (a, b, tol = 6) => a && b && Math.abs(a.x - b.x) <= tol && Math.abs(a.y - b.y) <= tol && Math.abs(a.w - b.w) <= tol && Math.abs(a.h - b.h) <= tol;

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  for (const [W, H] of [[1440, 900], [1280, 800]]) {
    const vp = `${W}x${H}`;
    const ctx = await browser.newContext({ viewport: { width: W, height: H }, deviceScaleFactor: 2 });
    const page = await ctx.newPage();
    const bad = [];
    page.on('response', (r) => { if (r.url().includes('/api/') && r.status() >= 400 && r.status() !== 401) bad.push(`${r.status()} ${r.url()}`); });
    page.on('pageerror', (e) => bad.push('pageerror ' + e.message));

    await page.goto(URL_);
    await page.waitForSelector('input[type=password]');
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', PASSWORD);
    await page.click('button[type=submit]');
    await page.waitForSelector('select[aria-label=Workspace]');
    await page.getByRole('tab', { name: /Office/ }).first().click();
    await page.waitForTimeout(900);

    // 1. initial Office: standby bitmap, no characters
    const art = await page.locator('svg image').first().getAttribute('href');
    const natural = await page.evaluate(() => { const i = [...document.querySelectorAll('svg image')][0]; return i ? i.getAttribute('href') : null; });
    const sprites = await page.locator('svg image[href*="claude-waiting"]').count();
    check(vp, 'Office awal memakai bitmap standby dan tanpa karakter/sprite', /standby/.test(art || '') && sprites === 0, `gambar=${natural} sprite=${sprites}`);
    await page.screenshot({ path: `${OUT}/${vp}-01-office-initial.png` });

    // 2. Waiting Area selected by default: exactly one dynamic frame, on Waiting Area
    let f = await frames(page);
    let wait = await hitbox(page, 'Waiting Area');
    check(vp, 'Awal: tepat satu bingkai dinamis, di Waiting Area', f.glow.length === 1 && f.reticle === 1 && near(f.glow[0], wait), `bingkai=${JSON.stringify(f.glow)} waiting=${JSON.stringify(wait)}`);

    // 3. select Development Room: the frame moves, nothing stays on Waiting Area
    await clickRoom(page, 'Development Room');
    f = await frames(page);
    const dev = await hitbox(page, 'Development Room');
    check(vp, 'Pilih Development Room: bingkai pindah, satu saja, tidak tersisa di Waiting Area', f.glow.length === 1 && f.reticle === 1 && near(f.glow[0], dev) && !near(f.glow[0], wait), `bingkai=${JSON.stringify(f.glow)} dev=${JSON.stringify(dev)}`);
    await page.screenshot({ path: `${OUT}/${vp}-02-development-selected.png` });

    // 4. back to Waiting Area
    await clickRoom(page, 'Waiting Area');
    f = await frames(page);
    check(vp, 'Pilih Waiting Area lagi: satu bingkai, di Waiting Area', f.glow.length === 1 && f.reticle === 1 && near(f.glow[0], wait), JSON.stringify(f.glow));
    await page.screenshot({ path: `${OUT}/${vp}-03-waiting-selected.png` });

    // 5. floor switching keeps a single frame and still navigates
    const floorBtns = page.locator('[aria-label="View scope"] button');
    const n = await floorBtns.count();
    let okFloors = n > 1; const seen = [];
    for (let i = 0; i < n; i++) {
      await floorBtns.nth(i).click();
      await page.waitForTimeout(300);
      const ff = await frames(page);
      const pressed = await floorBtns.nth(i).getAttribute('aria-pressed');
      seen.push(`${(await floorBtns.nth(i).innerText()).trim()}:frames=${ff.glow.length}:pressed=${pressed}`);
      if (ff.glow.length !== 1 || pressed !== 'true') okFloors = false;
      if (i === 0) await page.screenshot({ path: `${OUT}/${vp}-04-floor-${i}.png` });
    }
    check(vp, 'Ganti lantai: tombol aktif berpindah dan bingkai tetap satu', okFloors, seen.join(' | '));
    if (n) await floorBtns.nth(0).click();
    await page.waitForTimeout(300);

    // 6. select a room, then switch floor, then another room
    await clickRoom(page, 'Development Room');
    await floorBtns.nth(Math.min(1, n - 1)).click();
    await page.waitForTimeout(300);
    await clickRoom(page, 'Waiting Area');
    f = await frames(page);
    check(vp, 'Ruang→lantai→ruang: tetap satu bingkai di ruang terakhir', f.glow.length === 1 && near(f.glow[0], wait), JSON.stringify(f.glow));
    await page.screenshot({ path: `${OUT}/${vp}-05-after-navigation.png` });

    // 7. other modes still navigate, then Office again
    await page.getByRole('tab', { name: /Communication/ }).first().click(); await page.waitForTimeout(400);
    await page.getByRole('tab', { name: /Multi-Agent/ }).first().click(); await page.waitForTimeout(400);
    await page.getByRole('tab', { name: /Office/ }).first().click(); await page.waitForTimeout(600);
    f = await frames(page);
    check(vp, 'Pindah mode Communication/Multi-Agent/Office berjalan, Office kembali dengan satu bingkai', f.glow.length === 1, JSON.stringify(f.glow));

    check(vp, 'Tidak ada respons API >=400 (selain 401 login) dan tidak ada galat halaman', bad.length === 0, bad.join('; '));
    await ctx.close();
  }
  await browser.close();
  fs.writeFileSync(`${OUT}/browser-closure-results.json`, JSON.stringify(results, null, 2));
  const failed = results.filter((r) => !r.ok).length;
  console.log(`\nTOTAL ${results.length}  PASS ${results.length - failed}  FAIL ${failed}`);
  process.exit(failed ? 1 : 0);
})();
