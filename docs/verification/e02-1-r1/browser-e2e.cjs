/*
 * AHQ-E02.1-R1 browser E2E (real Google Chrome, headless) — 20-step walkthrough.
 * Needs: a disposable stack (SurrealDB + Control Plane + Vite dev) on loopback,
 * and `playwright-core` installed OUTSIDE the repo (e.g. in /tmp):
 *   AHQ_E2E_PASSWORD=<temporary owner password> AHQ_E2E_OUT=<dir for screenshots> \
 *   AHQ_E2E_URL=http://127.0.0.1:3000/ NODE_PATH=<tmp>/node_modules node browser-e2e.cjs
 * The temporary credential is supplied by the operator at run time; it is never stored here.
 */
const { chromium } = require('playwright-core');
const fs = require('fs');

const ENV = process['env'];
const URL_ = ENV.AHQ_E2E_URL || 'http://127.0.0.1:3000/';
const PASSWORD = ENV.AHQ_E2E_PASSWORD;
const OUT = ENV.AHQ_E2E_OUT || '/tmp/ahq-e2e-shots';
if (!PASSWORD) { console.error('AHQ_E2E_PASSWORD required'); process.exit(2); }
fs.mkdirSync(OUT, { recursive: true });

const FORBIDDEN = ['risdyanto', 'Risdyanto', 'agent-hq #9ab1', '49ab1', 'Claude · agent-hq', 'MrE', 'EIFS'];
const results = [];
let step = 0;
function check(name, ok, detail = '') {
  step += 1;
  results.push({ step, name, ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${String(step).padStart(2, '0')} ${name}${detail ? '  — ' + detail : ''}`);
}

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
  const page = await ctx.newPage();
  const responses = [];
  page.on('response', (r) => { if (r.url().includes('/api/')) responses.push({ method: r.request().method(), url: new URL(r.url()).pathname, status: r.status() }); });
  const shot = (n) => page.screenshot({ path: `${OUT}/${n}.png` });
  const text = () => page.locator('body').innerText();

  // 1. open Agent HQ
  await page.goto(URL_);
  await page.waitForSelector('input[type=password]');
  await shot('01-login');
  check('Buka Agent HQ: layar login tampil', true);

  // 2. login as owner
  await page.fill('input[autocomplete=username]', 'owner');
  await page.fill('input[type=password]', PASSWORD);
  await page.click('button[type=submit]');
  await page.waitForSelector('select[aria-label=Workspace]');
  check('Login sebagai owner berhasil', true);

  // 3. authenticated identity
  const me = await page.evaluate(async () => (await fetch('/api/me', { credentials: 'include' })).json());
  const hudAccount = await page.locator('button[aria-label^="Account menu"]').getAttribute('aria-label');
  check('Identitas terautentikasi: server /me = owner; HUD memakai principal itu', me.principal === 'owner' && /owner/.test(hudAccount || ''), `me.principal=${me.principal}; ${hudAccount}`);

  // 4. Office
  await page.getByRole('tab', { name: /Office/ }).first().click();
  await page.waitForTimeout(700);
  await shot('02-office-standby');
  check('Office terbuka', (await page.locator('svg image').count()) > 0);

  // 5. no seeded identity
  const officeText = await text();
  const svgHtml = await page.locator('svg').first().innerHTML();
  const leaked = FORBIDDEN.filter((f) => officeText.includes(f) || svgHtml.includes(f));
  const sprite = await page.locator('svg image[href*="claude-waiting"]').count();
  const art = await page.locator('svg image').first().getAttribute('href');
  check('Tidak ada identitas seed di Office/HUD (teks, SVG, sprite Claude, gambar standby)', leaked.length === 0 && sprite === 0 && /standby/.test(art || ''), `bocor=[${leaked}] sprite=${sprite} gambar=${art}`);

  // 6. LIVE absent without session; separate backend indicator present
  const liveEls = await page.locator('button, span, div').filter({ hasText: /^LIVE$/ }).count();
  const backendChip = await page.locator('[role=status]').filter({ hasText: /BACKEND/ }).first().innerText().catch(() => '');
  check('Badge LIVE tidak muncul tanpa sesi; indikator BACKEND terpisah tampil', liveEls === 0 && /BACKEND OK/.test(backendChip), `LIVE=${liveEls}; chip="${backendChip}"`);

  // 7. Attention Center closed; opens only by user click
  const openOnLoad = await page.locator('[aria-label="Close Attention Center"]').count();
  check('Attention Center tertutup saat Office pertama tampil', openOnLoad === 0, `popover terbuka=${openOnLoad}`);
  await page.getByRole('button', { name: /Needs you/i }).first().click();
  await page.waitForTimeout(300);
  const openAfterClick = await page.locator('[aria-label="Close Attention Center"]').count();
  const popText = openAfterClick ? await page.locator('body').innerText() : '';
  await shot('03-attention-opened-by-click');
  check('Attention Center terbuka hanya setelah klik pengguna; tanpa request palsu', openAfterClick === 1 && /No unresolved requests/i.test(popText), `popover=${openAfterClick}`);
  await page.locator('[aria-label="Close Attention Center"]').click();
  await page.waitForTimeout(200);

  // 8-9. Communication empty state
  await page.getByRole('tab', { name: /Communication/ }).first().click();
  await page.waitForTimeout(500);
  const commText = await text();
  await shot('04-communication-empty');
  check('Communication: empty state jujur', /Belum ada sesi/.test(commText) && !FORBIDDEN.some((f) => commText.includes(f)));

  // 10-11. Multi-Agent empty state
  await page.getByRole('tab', { name: /Multi-Agent/ }).first().click();
  await page.waitForTimeout(500);
  const maText = await text();
  await shot('05-multiagent-empty');
  check('Multi-Agent: empty state jujur', /Belum ada sesi/.test(maText) && !FORBIDDEN.some((f) => maText.includes(f)));
  await page.getByRole('tab', { name: /Office/ }).first().click();

  // 12. choose an actual workspace. Registration has no UI in E02: it is done through the
  // same-origin browser fetch (Origin + Host + CSRF header, through the Vite proxy).
  const regStatus = await page.evaluate(async () => (await fetch('/api/workspaces', { method: 'POST', credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: JSON.stringify({ name: 'proj-a' }) })).status);
  check('Registrasi workspace dari browser lewat proxy Vite = 201 (bukan 403)', regStatus === 201, `status=${regStatus}`);
  await page.reload();
  await page.waitForSelector('select[aria-label=Workspace]');
  const options = await page.locator('select[aria-label=Workspace] option').allTextContents();
  await page.selectOption('select[aria-label=Workspace]', { label: 'proj-a' });
  await page.waitForTimeout(800);
  await shot('06-workspace-selected');
  check('Pilih workspace aktual di UI', options.includes('proj-a'), JSON.stringify(options));

  // 13. no CSRF 403 in the browser
  const uiText = await text();
  const forbidden403 = responses.filter((r) => r.status === 403);
  check('Browser tidak menerima CSRF 403 (tidak ada respons 403, tidak ada pesan CSRF di UI)', forbidden403.length === 0 && !/CSRF/i.test(uiText), `403=${JSON.stringify(forbidden403)}`);

  // 14. server stored the selection
  const me2 = await page.evaluate(async () => (await fetch('/api/me', { credentials: 'include' })).json());
  const wsList = await page.evaluate(async () => (await fetch('/api/workspaces', { credentials: 'include' })).json());
  const expectedId = wsList.workspaces.find((w) => w.name === 'proj-a')?.id;
  check('Server menyimpan pilihan workspace (/me.workspace_id = id proj-a)', !!expectedId && me2.workspace_id === expectedId, `workspace_id=${me2.workspace_id}`);

  // 15-16. reload keeps the same workspace
  await page.reload();
  await page.waitForSelector('select[aria-label=Workspace]');
  await page.waitForTimeout(800);
  const checkedLabel = await page.locator('select[aria-label=Workspace] option:checked').textContent();
  const checkedValue = await page.locator('select[aria-label=Workspace]').inputValue();
  await shot('07-after-reload');
  check('Reload: workspace yang sama tetap terpilih', checkedLabel === 'proj-a' && checkedValue === expectedId, `label=${checkedLabel}`);

  // 17. Agent Profile
  const bar = await page.locator('div.border-b').filter({ hasText: 'Profil agen' }).first().innerText();
  check('Agent Profile dari database tampil (nama + revisi) dan Sesi native: 0', /Profil agen: owner · revisi 1/.test(bar) && /Sesi native: 0/.test(bar), bar.replace(/\n/g, ' | '));

  // 18. logout
  const cookiesBefore = await ctx.cookies();
  await page.getByRole('button', { name: 'Logout' }).click();
  await page.waitForSelector('input[type=password]');
  await shot('08-after-logout');
  check('Logout: kembali ke layar login', true);

  // 19-20. old cookie must be dead on the server
  await ctx.clearCookies();
  await ctx.addCookies(cookiesBefore);
  const oldMe = await page.evaluate(async () => (await fetch('/api/me', { credentials: 'include' })).status);
  const oldMutation = await page.evaluate(async () => (await fetch('/api/me/workspace', { method: 'PUT', credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: JSON.stringify({ workspace_id: 'x' }) })).status);
  check('Cookie lama dipakai ulang: GET /me dan mutasi = 401', oldMe === 401 && oldMutation === 401, `GET /me=${oldMe}; PUT /me/workspace=${oldMutation}`);

  const statuses = responses.reduce((acc, r) => { const k = `${r.status}`; acc[k] = (acc[k] || 0) + 1; return acc; }, {});
  console.log('RESPONSE_STATUS_COUNTS', JSON.stringify(statuses));
  const failed = results.filter((r) => !r.ok);
  console.log(`E2E_SUMMARY steps=${results.length} pass=${results.length - failed.length} fail=${failed.length}`);
  fs.writeFileSync(`${OUT}/results.json`, JSON.stringify({ results, statuses }, null, 2));
  await browser.close();
  process.exit(failed.length ? 1 : 0);
})().catch((e) => { console.log('CRASH', e.message); process.exit(1); });
