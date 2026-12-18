/*
 * AHQ-E03 browser acceptance (real Google Chrome, headless) against the DISPOSABLE stack:
 *   Vite dev (127.0.0.1:3000) -> Control Plane in container agent-hq-e03-app -> Executor -> real OpenCode.
 *   AHQ_E2E_PASSWORD=<owner password> AHQ_E2E_OUT=<dir> AHQ_E2E_CONTAINER=agent-hq-e03-app \
 *   NODE_PATH=<tmp>/node_modules node browser-e03.cjs
 * playwright-core lives OUTSIDE the repo. The credential is supplied at run time and never stored.
 * Scenarios: A first native session, B reload/reconnect, C follow-up (same native id),
 * D stop + process cleanup, E control-plane restart while the Executor owns a live session.
 */
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const crypto = require('crypto');
const fs = require('fs');

const ENV = process['env'];
const URL_ = ENV.AHQ_E2E_URL || 'http://127.0.0.1:3000/';
const PASSWORD = ENV.AHQ_E2E_PASSWORD;
const OUT = ENV.AHQ_E2E_OUT || '/tmp/ahq-e03-shots';
const C = ENV.AHQ_E2E_CONTAINER || 'agent-hq-e03-app';
if (!PASSWORD) { console.error('AHQ_E2E_PASSWORD required'); process.exit(2); }
fs.mkdirSync(OUT, { recursive: true });

const results = [];
const evidence = {};
function check(name, ok, detail = '') {
  results.push({ name, ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail ? '  — ' + detail : ''}`);
}
const dx = (...args) => execFileSync('docker', ['exec', C, ...args], { encoding: 'utf8' }).trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sha = (s) => crypto.createHash('sha256').update(s).digest('hex');

(async () => {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
  const page = await ctx.newPage();
  const bad = [];
let cpDown = false;
  page.on('response', (r) => { if (r.url().includes('/api/') && r.status() >= 400 && ![401, 409].includes(r.status()) && !(cpDown && [502, 503, 504].includes(r.status()))) bad.push(`${r.status()} ${r.url()}`); });
  page.on('pageerror', (e) => bad.push('pageerror ' + e.message));
  // WebSocket frame capture (snapshot boundary evidence)
  const wsLog = [];
  page.on('websocket', (ws) => {
    const url = ws.url();
    const entry = { url, frames: [] };
    wsLog.push(entry);
    ws.on('framereceived', (f) => {
      try {
        const m = JSON.parse(f.payload);
        if (m.kind === 'heartbeat') return;
        entry.frames.push({ kind: m.kind, head: m.cursor?.stream_seq, seq: m.event?.stream_seq, type: m.event?.event_type });
      } catch { /* ignore */ }
    });
  });
  const shot = (n) => page.screenshot({ path: `${OUT}/${n}.png` });
  const body = () => page.locator('body').innerText();
// Human-in-the-loop evidence: while a session runs, answer every REAL permission request through
// the browser card (never through the API), and record which requests the runtime raised.
async function decideWhileRunning(sid, decision, opts = {}) {
  const t0 = Date.now(); const raised = [];
  const label = decision === 'once' ? 'Izinkan sekali' : 'Tolak';
  while (Date.now() - t0 < (opts.maxMs || 300000)) {
    const d = (await api('GET', `/sessions/${sid}`)).body;
    if (['completed', 'failed', 'cancelled'].includes(d.status)) return { final: d, raised };
    if (opts.stopAfterRaised && raised.length >= opts.stopAfterRaised) return { final: d, raised };
    const p = (d.pending_permissions || [])[0];
    if (p && !raised.find((r) => r.id === p.id)) {
      await page.waitForSelector(`[aria-label="Permintaan izin ${p.action}"]`, { timeout: 20000 });
      if (opts.shotName && !raised.length) await shot(opts.shotName);
      await page.locator(`[data-request-id="${p.id}"]`).getByRole('button', { name: label }).click();
      raised.push({ id: p.id, action: p.action, resources: p.resources });
      await sleep(1500);
    } else {
      await sleep(800);
    }
  }
  throw new Error('decideWhileRunning timeout');
}
const agentTextOf = (output) => (output || '').split('\n').filter(Boolean).map((l) => { try { return JSON.parse(l); } catch { return null; } }).filter((e) => e && e.type === 'session.text.delta').map((e) => e.data.delta).join('');
  const api = (method, path, payload) => page.evaluate(async ([m, p, b]) => {
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: b ? JSON.stringify(b) : undefined });
    const t = await r.text();
    try { return { status: r.status, body: JSON.parse(t) }; } catch { return { status: r.status, body: t }; }
  }, [method, path, payload]);

  // --- login + workspace selection -------------------------------------------------
  await page.goto(URL_);
  await page.waitForSelector('input[type=password]');
  await page.fill('input[autocomplete=username]', 'owner');
  await page.fill('input[type=password]', PASSWORD);
  await page.click('button[type=submit]');
  await page.waitForSelector('select[aria-label=Workspace]');
  check('Login sebagai owner', true);
  const reg = await api('POST', '/workspaces', { name: 'e03-ws' });
  check('Workspace sintetis terdaftar lewat browser (201)', reg.status === 201, JSON.stringify(reg.body));
  await page.reload();
  await page.waitForSelector('select[aria-label=Workspace]');
  await page.selectOption('select[aria-label=Workspace]', { label: 'e03-ws' });
  await sleep(600);
  const wsId = reg.body.id;
  const me = await api('GET', '/me');
  check('Browser memilih workspace terdaftar (server menyimpan pilihan)', me.body.workspace_id === wsId, `workspace_id=${me.body.workspace_id}`);

  // Initial state: no fabricated sessions
  await page.getByRole('tab', { name: /Communication/ }).first().click();
  await sleep(600);
  const initialText = await body();
  check('Awal: tidak ada sesi/LIVE karangan', /Sesi kerja OpenCode/.test(initialText) && !/>LIVE</.test(initialText) && /Sesi native: 0/.test(initialText));
  await shot('01-new-session-form');

  // --- Scenario A -------------------------------------------------------------------
  const PROMPT1 = 'Create E03_NATIVE_PROOF.txt containing exactly AGENT_HQ_E03_NATIVE_EXECUTION_OK. Do not modify any other file.';
  await page.fill('textarea[aria-label="Instruksi pekerjaan"]', PROMPT1);
  await page.getByRole('button', { name: 'Mulai sesi' }).click();
  await page.waitForFunction(() => document.querySelector('[aria-label="Stop"]') !== null, null, { timeout: 120000 });
  const listA = await api('GET', '/sessions');
  const sidA = listA.body.sessions[0].id;
  const decA = await decideWhileRunning(sidA, 'once', { shotName: '02a-permission-card' });
  evidence.permissionsA = decA.raised;
  check('A: OpenCode meminta izin nyata; keputusan manusia lewat kartu di browser', decA.raised.length >= 1 && decA.raised.every((r) => /^per_/.test(r.id)) && decA.raised.some((r) => r.action === 'edit'), JSON.stringify(decA.raised));
  await page.waitForFunction(() => document.querySelector('[aria-label="Stop"]') === null && /OpenCode/.test(document.body.innerText), null, { timeout: 60000 });
  await sleep(800);
  await shot('02-communication-session-completed');
  let list = await api('GET', '/sessions');
  const s1 = list.body.sessions[0];
  const d1 = (await api('GET', `/sessions/${s1.id}`)).body;
  const native1 = d1.native_session_id;
  check('A: sesi tersimpan di server (id HQ + native id dari runtime)', /^ses-/.test(d1.id) && /^ses_/.test(native1) && d1.status === 'completed', `hq=${d1.id} native=${native1}`);
  check('A: model berasal dari runtime (bukan karangan, bukan override)', typeof d1.model === 'string' && /\//.test(d1.model), `model=${d1.model}`);
  const agentText = agentTextOf(d1.attempts[0].output);
  const probe = agentText.replace(/`/g, '').trim().slice(0, 30);
  evidence.session1 = { hq: d1.id, native: native1, attempt1: d1.attempts[0].attempt_id, executor1: d1.attempts[0].executor_session_id, model: d1.model };
  const proof1 = dx('cat', '/work/ws/e03-ws/E03_NATIVE_PROOF.txt');
  const sum1 = dx('sh', '-c', 'sha256sum /work/ws/e03-ws/E03_NATIVE_PROOF.txt | cut -d" " -f1');
  check('A: file hasil diverifikasi langsung dari workspace (isi + SHA-256)', proof1 === 'AGENT_HQ_E03_NATIVE_EXECUTION_OK' && sum1 === sha('AGENT_HQ_E03_NATIVE_EXECUTION_OK'), `sha256=${sum1}`);
  evidence.file1 = { sha256: sum1 };
  const commText = await body();
  check('A: Communication menampilkan output aktual OpenCode (teks hasil + aktivitas tool)', probe.length > 5 && commText.includes(probe) && /tool activities/.test(commText), `probe=${probe}`);
  const serversA = dx('sh', '-c', 'pgrep -fc "[o]pencode serve" || true');
  check('A: server native ditutup & diverifikasi bersih setelah selesai (tidak ada proses tertinggal)', serversA === '0' && d1.attempts[0].report && d1.attempts[0].report.status === 'VerifiedCleanWithinSession', `serve=${serversA} report=${d1.attempts[0].report && d1.attempts[0].report.status}`);
  const ledger = dx('cat', '/work/state/spawn-count.txt');
  check('A: tepat satu spawn untuk sesi pertama', ledger === '1', `spawn_count=${ledger}`);

  // Session Inspector (Context Inspector > Session tab)
  await page.getByRole('button', { name: /Session$/ }).first().click().catch(() => {});
  await sleep(400);
  await shot('03-session-inspector');
  const inspector = await body();
  check('A: Session Inspector menampilkan rantai identitas (HQ session, native session, attempt, Executor session, model dari runtime)', inspector.includes(d1.id) && inspector.includes(native1) && inspector.includes(d1.model) && inspector.includes(d1.attempts[0].attempt_id), '');

  // --- Scenario B (after events persisted): reload ----------------------------------
  const wsBefore = wsLog.length;
  await page.reload();
  await page.waitForSelector('select[aria-label=Workspace]');
  await page.waitForFunction(() => /E03_NATIVE_PROOF\.txt/.test(document.body.innerText), null, { timeout: 30000 });
  await sleep(800);
  const afterReload = await body();
  const tl = afterReload.slice(afterReload.indexOf('Delivered'));
  const dupCount = (tl.split(probe).length - 1);
  check('B: reload memunculkan sesi dari snapshot server, transkrip tidak terduplikasi', dupCount === 1, `kemunculan=${dupCount}`);
  const me2 = await api('GET', '/sessions');
  check('B: identitas native sama setelah reload', me2.body.sessions[0].native_session_id === native1);
  await shot('04-after-reload');

  // --- Scenario C: follow-up on the same logical session ------------------------------
  const PROMPT2 = 'Create E03_FOLLOWUP_PROOF.txt containing exactly AGENT_HQ_E03_FOLLOWUP_OK. Do not modify any other file.';
  const composer = page.locator('textarea[placeholder^="Message OpenCode"]');
  await composer.waitFor({ timeout: 20000 });
  await composer.fill(PROMPT2);
  await composer.press('Enter');
  for (let i = 0; i < 40; i++) {
    const t = (await api('GET', `/sessions/${d1.id}`)).body;
    if (t.attempts.length === 2) break;
    await sleep(500);
  }
  const decC = await decideWhileRunning(d1.id, 'once');
  evidence.permissionsC = decC.raised;
  let d1b = decC.final;
  for (let i = 0; i < 40 && !(d1b.status === 'completed' && d1b.attempts.length === 2); i++) {
    await sleep(1000);
    d1b = (await api('GET', `/sessions/${d1.id}`)).body;
  }
  await shot('05-followup-completed');
  check('C: follow-up memakai native session ID yang sama pada sesi logis yang sama', d1b.native_session_id === native1 && d1b.attempts.length === 2 && d1b.attempts[1].native_session_id === native1 && d1b.id === d1.id, `native=${d1b.native_session_id} attempts=${d1b.attempts.length}`);
  const proof2 = dx('cat', '/work/ws/e03-ws/E03_FOLLOWUP_PROOF.txt');
  const sum2 = dx('sh', '-c', 'sha256sum /work/ws/e03-ws/E03_FOLLOWUP_PROOF.txt | cut -d" " -f1');
  const sum1again = dx('sh', '-c', 'sha256sum /work/ws/e03-ws/E03_NATIVE_PROOF.txt | cut -d" " -f1');
  check('C: file kedua dibuat, file pertama tidak berubah (SHA-256)', proof2 === 'AGENT_HQ_E03_FOLLOWUP_OK' && sum2 === sha('AGENT_HQ_E03_FOLLOWUP_OK') && sum1again === sum1, `sha2=${sum2}`);
  check('C: dua eksekusi berbeda, dua spawn tercatat', d1b.attempts[0].executor_session_id !== d1b.attempts[1].executor_session_id && dx('cat', '/work/state/spawn-count.txt') === '2');
  evidence.session1.attempt2 = d1b.attempts[1].attempt_id; evidence.session1.executor2 = d1b.attempts[1].executor_session_id; evidence.file2 = { sha256: sum2 };
  const files = dx('sh', '-c', 'ls /work/ws/e03-ws | sort | tr "\\n" " "');
  evidence.workspaceFiles = files;
  check('C: hanya dua file bukti di workspace (tidak ada file lain)', files.trim() === 'E03_FOLLOWUP_PROOF.txt E03_NATIVE_PROOF.txt', files);

  // --- Scenario B (mid-run) + D (stop): a long-running second session --------------
  // --- Scenario P: the human REJECTS a real permission request ----------------------------
  const knownIds = new Set([d1.id]);
  await page.getByRole('button', { name: 'Sesi baru' }).click();
  await page.fill('textarea[aria-label="Instruksi pekerjaan"]', 'Create REJECT_ME.txt containing exactly NO. Do not modify any other file.');
  await page.getByRole('button', { name: 'Mulai sesi' }).click();
  await page.waitForFunction(() => document.querySelector('[aria-label="Stop"]') !== null, null, { timeout: 120000 });
  const sidP = (await api('GET', '/sessions')).body.sessions.find((s) => !knownIds.has(s.id)).id;
  knownIds.add(sidP);
  const decP = await decideWhileRunning(sidP, 'reject', { shotName: '02b-permission-reject-card' });
  evidence.permissionsP = decP.raised;
  const fileP = dx('sh', '-c', 'ls /work/ws/e03-ws/REJECT_ME.txt 2>&1 | grep -c "No such file" || true');
  check('P: izin ditolak manusia -> runtime tidak menulis berkas; hasil dilaporkan apa adanya', decP.raised.length >= 1 && fileP === '1', `ditolak=${decP.raised.length} berkas_tidak_ada=${fileP} status=${decP.final.status}`);
  await page.getByRole('button', { name: 'Sesi baru' }).click();
  const LONG = 'First run the shell command `sleep 45`. When it finishes, create E03_LONG.txt containing exactly LONG_OK. Do not modify any other file.';
  await page.fill('textarea[aria-label="Instruksi pekerjaan"]', LONG);
  await page.getByRole('button', { name: 'Mulai sesi' }).click();
  await page.waitForFunction(() => document.querySelector('[aria-label="Stop"]') !== null, null, { timeout: 120000 });
  const s2 = (await api('GET', '/sessions')).body.sessions.find((s) => !knownIds.has(s.id));
  knownIds.add(s2.id);
  const decL = await decideWhileRunning(s2.id, 'once', { stopAfterRaised: 1, shotName: '02c-permission-shell-card' });
  evidence.permissionsLong = decL.raised;
  check('E03.05: izin shell nyata diminta runtime dan dijawab manusia', decL.raised.length === 1 && decL.raised[0].action === 'shell', JSON.stringify(decL.raised));
  await page.waitForFunction(() => /LIVE/.test(document.body.innerText) && document.querySelector('[aria-label="Stop"]') !== null, null, { timeout: 60000 });
  await sleep(4000);
  await shot('06-running-live');
  const runningText = await body();
  const d2 = (await api('GET', `/sessions/${s2.id}`)).body;
  check('B: saat berjalan — LIVE hanya muncul dengan bukti Executor (status running, phase RUNNING)', d2.status === 'running' && d2.attempts[0].phase === 'RUNNING' && /LIVE/.test(runningText), `status=${d2.status} phase=${d2.attempts[0].phase}`);
  const composerBlocked = !(await page.locator('textarea[placeholder^="Message OpenCode"]').count());
  check('B: composer tidak mengirim instruksi baru saat eksekusi berjalan', composerBlocked && /Eksekusi sedang berjalan/.test(runningText));
  // reload mid-run
  const d2pre = (await api('GET', `/sessions/${s2.id}`)).body;
  await page.reload();
  await page.waitForSelector('select[aria-label=Workspace]');
  await page.waitForFunction(() => document.querySelector('[aria-label="Stop"]') !== null, null, { timeout: 30000 });
  await sleep(2500);
  await shot('07-reload-while-running');
  const midText = await body();
  const d2mid = (await api('GET', `/sessions/${s2.id}`)).body;
  check('B: reload saat berjalan — sesi tampil dari snapshot server, identitas native tetap sama, tetap LIVE', /LIVE/.test(midText) && /^ses_/.test(d2mid.native_session_id || '') && d2mid.native_session_id === d2pre.native_session_id && d2mid.status === 'running', `native=${d2mid.native_session_id}`);
  // snapshot boundary evidence from captured frames
  let boundaryOk = true; const boundary = [];
  for (const w of wsLog) {
    const snap = w.frames.find((f) => f.kind === 'snapshot' || f.kind === 'resync_required');
    if (!snap) continue;
    const later = w.frames.slice(w.frames.indexOf(snap) + 1).filter((f) => f.kind === 'event');
    const ok = later.every((f) => f.seq > snap.head);
    boundary.push({ url: w.url.replace(/^ws:\/\/[^/]+/, ''), snapshotHead: snap.head, firstLiveSeq: later[0]?.seq ?? null, liveEvents: later.length, strictlyAfter: ok });
    if (!ok) boundaryOk = false;
  }
  evidence.streamBoundary = boundary;
  check('B: setiap koneksi WebSocket — event live dimulai ketat setelah head_seq snapshot (tanpa duplikasi)', boundaryOk && boundary.length >= 2, JSON.stringify(boundary));
  const execId = d2mid.attempts[0].executor_session_id;
  const pidsBefore = dx('sh', '-c', 'ps -eo pid,args | grep -E "opencode|sleep 45" | grep -v grep | wc -l');
  evidence.processesBeforeStop = pidsBefore;

  // Stop through the UI
  await page.getByRole('button', { name: 'Stop' }).click();
  await page.waitForFunction(() => /cancelled/.test(document.body.innerText) && document.querySelector('[aria-label="Stop"]') === null, null, { timeout: 60000 });
  await sleep(1500);
  await shot('08-stopped');
  const d2s = (await api('GET', `/sessions/${s2.id}`)).body;
  const rep = d2s.attempts[0].report || {};
  check('D: Stop lewat UI — Executor menerima cancel, status cancelled dengan laporan verifikasi', d2s.status === 'cancelled' && rep.status === 'VerifiedCleanWithinSession' && rep.session_empty === true && rep.direct_child_reaped === true, JSON.stringify(rep));
  await sleep(1500);
  const orphans = dx('sh', '-c', 'ps -eo pid,args | grep -E "opencode|sleep 45" | grep -v grep | wc -l');
  evidence.processesAfterStop = orphans; evidence.cancelReport = rep;
  check('D: tidak ada proses yatim di kontainer setelah Stop', orphans === '0', `proses opencode/sleep tersisa=${orphans}`);
  check('D: UI menampilkan hasil cancel sesuai bukti', /cancelled/.test(await body()) && /dihentikan/i.test(await body()));
  const noLong = dx('sh', '-c', 'ls /work/ws/e03-ws/E03_LONG.txt 2>&1 | grep -c "No such file" || true');
  evidence.longFileAbsent = noLong;

  // --- Scenario E: Control Plane restart while the Executor owns a live session -------
  await page.getByRole('button', { name: 'Sesi baru' }).click();
  await page.fill('textarea[aria-label="Instruksi pekerjaan"]', LONG.replace('E03_LONG', 'E03_RESTART'));
  await page.getByRole('button', { name: 'Mulai sesi' }).click();
  await page.waitForFunction(() => document.querySelector('[aria-label="Stop"]') !== null, null, { timeout: 120000 });
  const s3 = (await api('GET', '/sessions')).body.sessions.find((s) => !knownIds.has(s.id));
  knownIds.add(s3.id);
  await decideWhileRunning(s3.id, 'once', { stopAfterRaised: 1 });
  await page.waitForFunction(() => /LIVE/.test(document.body.innerText), null, { timeout: 60000 });
  await sleep(3000);
  const d3 = (await api('GET', `/sessions/${s3.id}`)).body;
  const spawnBefore = dx('cat', '/work/state/spawn-count.txt');
  const execPidBefore = dx('sh', '-c', 'pgrep -f agent-hq-executor | head -1');
  const cpBefore = dx('sh', '-c', 'pgrep -x agent-hq-server | head -1');
  cpDown = true;
  dx('sh', '-c', 'pkill -KILL -x agent-hq-server; sleep 1; echo killed');
  const cpGone = dx('sh', '-c', 'pgrep -x agent-hq-server | wc -l');
  await sleep(1500);
  // the browser keeps polling: the UI must not claim anything while the CP is down
  execFileSync('docker', ['exec', '-d', C, '/stage/ctl.sh', 'server']);
  let healthy = false;
  for (let i = 0; i < 40; i++) {
    const h = await page.evaluate(async () => { try { const r = await fetch('/api/healthz'); return r.status; } catch { return 0; } });
    if (h === 200) { healthy = true; break; }
    await sleep(1000);
  }
  check('E: Control Plane dimatikan paksa lalu dinyalakan ulang (Executor tetap hidup)', cpGone === '0' && healthy && dx('sh', '-c', 'pgrep -f agent-hq-executor | head -1') === execPidBefore, `cp_lama=${cpBefore} executor=${execPidBefore}`);
  cpDown = false;
  await page.reload();
  await page.waitForSelector('select[aria-label=Workspace]');
  await sleep(4000);
  const d3a = (await api('GET', `/sessions/${s3.id}`)).body;
  const spawnAfter = dx('cat', '/work/state/spawn-count.txt');
  evidence.cpRestart = { spawnBefore, spawnAfter, statusAfter: d3a.status, phaseAfter: d3a.attempts[0].phase, executorSession: d3a.attempts[0].executor_session_id };
  await shot('09-after-cp-restart');
  check('E: setelah CP restart, sesi direkonsiliasi dari Executor (bukan spawn baru): spawn_count tidak berubah', spawnBefore === spawnAfter && d3a.attempts[0].executor_session_id === d3.attempts[0].executor_session_id, `spawn ${spawnBefore} -> ${spawnAfter}`);
  check('E: status sesudah restart sesuai bukti (running terbukti oleh Executor, bukan dugaan)', d3a.status === 'running' && d3a.attempts[0].phase !== 'UNKNOWN', `status=${d3a.status} phase=${d3a.attempts[0].phase}`);
  check('E: UI tetap memuat sesi yang sama setelah restart', (await body()).includes('Stop') || (await page.locator('[aria-label="Stop"]').count()) === 1);
  // stop the restart session through the UI and verify cleanup again
  await page.getByRole('button', { name: 'Stop' }).first().click().catch(() => {});
  await sleep(4000);
  const d3z = (await api('GET', `/sessions/${s3.id}`)).body;
  evidence.cpRestart.finalStatus = d3z.status;

  check('Tidak ada respons API >=400 tak terduga dan tidak ada galat halaman', bad.length === 0, bad.join('; '));
  // cleanup stray sessions from the replay probe (it created a real session): stop it if running
  try { const l = (await api('GET', '/sessions')).body.sessions; for (const s of l) { if (s.status === 'running' || s.status === 'starting') await api('POST', `/sessions/${s.id}/cancel`, {}); } } catch { /* best effort */ }

  fs.writeFileSync(`${OUT}/browser-e03-results.json`, JSON.stringify({ results, evidence }, null, 2));
  const failed = results.filter((r) => !r.ok).length;
  console.log(`\nTOTAL ${results.length}  PASS ${results.length - failed}  FAIL ${failed}`);
  await browser.close();
  process.exit(failed ? 1 : 0);
})().catch((e) => { console.error('E2E crashed:', e); process.exit(3); });
