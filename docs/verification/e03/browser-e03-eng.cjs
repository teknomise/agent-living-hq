/*
 * AHQ-E03 CP02 — one real bounded engineering task through Chrome (disposable workspace e03-eng).
 * Run: AHQ_E2E_PASSWORD=... AHQ_E2E_OUT=<dir> AHQ_E2E_CONTAINER=agent-hq-e03-app NODE_PATH=<tmp>/node_modules node browser-e03-eng.cjs
 * Every permission request is answered through the browser card; results are verified from the container.
 */
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const fs = require('fs');
const ENV = process['env'];
const URL_ = ENV.AHQ_E2E_URL || 'http://127.0.0.1:3000/';
const PASSWORD = ENV.AHQ_E2E_PASSWORD;
const OUT = ENV.AHQ_E2E_OUT || '/tmp/ahq-e03-shots';
const C = ENV.AHQ_E2E_CONTAINER || 'agent-hq-e03-app';
if (!PASSWORD) { console.error('AHQ_E2E_PASSWORD required'); process.exit(2); }
fs.mkdirSync(OUT, { recursive: true });
const results = [];
const check = (n, ok, d = '') => { results.push({ name: n, ok, detail: d }); console.log(`${ok ? 'PASS' : 'FAIL'}  ${n}${d ? '  — ' + d : ''}`); };
const dx = (...a) => { try { return execFileSync('docker', ['exec', C, ...a], { encoding: 'utf8' }); } catch (e) { return (e.stdout || '') + (e.stderr || ''); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
  const page = await ctx.newPage();
  const bad = [];
  page.on('response', (r) => { if (r.url().includes('/api/') && r.status() >= 400 && ![401, 409].includes(r.status())) bad.push(`${r.status()} ${r.url()}`); });
  page.on('pageerror', (e) => bad.push('pageerror ' + e.message));
  const shot = (n) => page.screenshot({ path: `${OUT}/${n}.png` });
  const api = (method, path, payload) => page.evaluate(async ([m, p, b]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: b ? JSON.stringify(b) : undefined });
    const t = await r.text();
    try { return { status: r.status, body: JSON.parse(t) }; } catch { return { status: r.status, body: t }; }
  }, [method, path, payload]);

  await page.goto(URL_);
  await page.waitForSelector('input[type=password]');
  await page.fill('input[autocomplete=username]', 'owner');
  await page.fill('input[type=password]', PASSWORD);
  await page.click('button[type=submit]');
  await page.waitForSelector('select[aria-label=Workspace]');
  const reg = await api('POST', '/workspaces', { name: 'e03-eng' });
  check('Workspace tugas teknis terdaftar (201)', reg.status === 201, JSON.stringify(reg.body));
  await page.reload();
  await page.waitForSelector('select[aria-label=Workspace]');
  await page.selectOption('select[aria-label=Workspace]', { label: 'e03-eng' });
  await sleep(600);
  await page.getByRole('tab', { name: /Communication/ }).first().click();
  await sleep(500);

  const testShaBefore = dx('sh', '-c', 'sha256sum /work/ws/e03-eng/test_mathlib.py | cut -d" " -f1').trim();
  const before = dx('sh', '-c', 'cd /work/ws/e03-eng && python3 -m unittest 2>&1 | tail -3');
  check('Awal: uji gagal (bug nyata ada)', /FAILED/.test(before), before.replace(/\n/g, ' | '));

  const PROMPT = 'The unit tests in this workspace fail. Run `python3 -m unittest`, find the bug in mathlib.py and fix it. Do NOT modify test_mathlib.py and do not create any other files. Then run the tests again and report the result.';
  await page.getByRole('button', { name: 'Sesi baru' }).click();
  await page.fill('textarea[aria-label="Instruksi pekerjaan"]', PROMPT);
  await page.fill('input[aria-label="Lingkup pekerjaan (opsional)"]', 'Hanya mathlib.py. Dilarang mengubah test_mathlib.py atau membuat berkas lain.');
  await page.fill('input[aria-label="Kriteria selesai (opsional)"]', 'python3 -m unittest lulus semua; test_mathlib.py tidak berubah.');
  await shot('e09-01-form');
  await page.getByRole('button', { name: 'Mulai sesi' }).click();
  await page.waitForFunction(() => document.querySelector('[aria-label="Stop"]') !== null, null, { timeout: 120000 });
  const sid = (await api('GET', '/sessions')).body.sessions[0].id;

  const raised = [];
  const t0 = Date.now();
  let final;
  while (Date.now() - t0 < 420000) {
    const d = (await api('GET', `/sessions/${sid}`)).body;
    if (['completed', 'failed', 'cancelled'].includes(d.status)) { final = d; break; }
    const p = (d.pending_permissions || [])[0];
    if (p && !raised.find((r) => r.id === p.id)) {
      await page.waitForSelector(`[aria-label="Permintaan izin ${p.action}"]`, { timeout: 20000 });
      if (raised.length === 0) await shot('e09-02-permission-card');
      await page.locator(`[data-request-id="${p.id}"]`).getByRole('button', { name: 'Izinkan sekali' }).click();
      raised.push({ id: p.id, action: p.action, resources: p.resources });
      await sleep(1500);
    } else await sleep(800);
  }
  check('Sesi mencapai status akhir completed (bukti runtime)', final && final.status === 'completed', `status=${final && final.status}`);
  console.log('PERMISSIONS ' + JSON.stringify(raised));
  check('Izin nyata diminta runtime dan dijawab manusia lewat kartu', raised.length >= 1 && raised.every((r) => /^per_/.test(r.id)), `${raised.length} permintaan`);
  await sleep(1000);
  await shot('e09-03-completed');

  // Independent verification (container, not the agent's claim)
  const after = dx('sh', '-c', 'cd /work/ws/e03-eng && python3 -m unittest 2>&1 | tail -4');
  check('Verifikasi independen: python3 -m unittest lulus', /OK/.test(after) && !/FAILED/.test(after), after.replace(/\n/g, ' | '));
  const testShaAfter = dx('sh', '-c', 'sha256sum /work/ws/e03-eng/test_mathlib.py | cut -d" " -f1').trim();
  check('test_mathlib.py tidak berubah (SHA-256)', testShaBefore === testShaAfter, testShaAfter);
  const files = dx('sh', '-c', 'cd /work/ws/e03-eng && ls -A | grep -v __pycache__ | sort | tr "\\n" " "').trim();
  check('Tidak ada berkas lain dibuat', files === 'mathlib.py test_mathlib.py', files);
  const diff = dx('sh', '-c', 'cd /work/ws/e03-eng && diff -u /tmp/mathlib.orig mathlib.py || true');
  fs.writeFileSync(`${OUT}/e09-mathlib.diff`, diff);
  console.log('DIFF\n' + diff);
  check('Diff nyata pada mathlib.py (perbaikan average)', /^-.*len\(values\) - 1/m.test(diff) && /^\+.*len\(values\)/m.test(diff));

  // Server-side evidence + context
  const d = (await api('GET', `/sessions/${sid}`)).body;
  const ev = d.attempts[d.attempts.length - 1].evidence;
  check('Bukti server mencatat mathlib.py termodifikasi, tanpa berkas tambahan', ev && ev.modified.some((f) => f.path === 'mathlib.py') && ev.added.length === 0, JSON.stringify(ev));
  check('Konteks kerja tersimpan (tujuan, lingkup, kriteria, profil)', d.work_context && /unit tests/.test(d.work_context.objective) && /Hanya mathlib/.test(d.work_context.scope) && /lulus/.test(d.work_context.acceptance) && d.work_context.agent_profile.principal === 'owner', JSON.stringify(d.work_context).slice(0, 200));
  check('Penerimaan belum dinilai (selesai eksekusi bukan penerimaan)', d.acceptance && d.acceptance.status === 'NOT_ASSESSED');
  check('Native session id & model dari runtime', /^ses_/.test(d.native_session_id) && /\//.test(d.model || ''), `${d.native_session_id} ${d.model}`);
  const rep = d.attempts[d.attempts.length - 1].report;
  check('Server native ditutup bersih', rep && rep.status === 'VerifiedCleanWithinSession' && dx('sh', '-c', 'pgrep -fc "[o]pencode serve" || true').trim() === '0', rep && rep.status);

  await page.reload();
  await page.waitForSelector('select[aria-label=Workspace]');
  await sleep(1500);
  await page.getByRole('button', { name: /Session$/ }).first().click().catch(() => {});
  await sleep(500);
  const txt = await page.locator('body').innerText();
  check('Reload: Session Inspector menampilkan tujuan, bukti berkas, penerimaan belum dinilai', /Tujuan/.test(txt) && /mathlib\.py/.test(txt) && /belum dinilai/.test(txt));
  await shot('e09-04-inspector-after-reload');
  check('Tidak ada respons API >=400 tak terduga / galat halaman', bad.length === 0, bad.join(' | '));
  const stats = dx('sh', '-c', 'cat /sys/fs/cgroup/pids.current 2>/dev/null; cat /sys/fs/cgroup/memory.current 2>/dev/null; cat /sys/fs/cgroup/memory.peak 2>/dev/null').trim().replace(/\n/g, ' ');
  console.log('CGROUP pids/mem/peak: ' + stats);
  fs.writeFileSync(`${OUT}/browser-e03-eng-results.json`, JSON.stringify({ results, permissions: raised, session: { hq: d.id, native: d.native_session_id, model: d.model }, diff }, null, 2));
  console.log(`TOTAL ${results.length}  PASS ${results.filter((r) => r.ok).length}  FAIL ${results.filter((r) => !r.ok).length}`);
  await browser.close();
  console.log('done');
})().catch((e) => { console.error('E2E crashed', e); process.exit(1); });
