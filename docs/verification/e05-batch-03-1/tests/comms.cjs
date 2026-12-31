// The flows of E05 batch 3.1 in a real Chrome, against a server the test plays (fixtures).
// usage: npm run build && NODE_PATH=<with playwright-core and axe-core> SHOTS=<dir> node comms.cjs
const fs = require('fs');
const c = require('./comms-harness.cjs');
const { sleep, say, toolOk } = c;

let bad = 0;
let count = 0;
const check = (name, ok, detail = '') => {
  count++;
  if (!ok) bad++;
  console.log(`${ok ? 'PASS' : 'NOT-OK'}  ${name}${detail ? ' - ' + detail : ''}`);
};

const pane = (page) => page.evaluate(() => {
  const log = document.querySelector('[data-conversation]');
  return {
    text: log?.innerText ?? '',
    users: document.querySelectorAll('[data-conversation] [data-message="user"]').length,
    agents: document.querySelectorAll('[data-conversation] [data-message="agent"]').length,
    streaming: document.querySelectorAll('[data-conversation] [data-streaming]').length,
    block: document.querySelector('[data-send-block]')?.innerText ?? '',
    atEnd: log ? log.scrollHeight - log.scrollTop - log.clientHeight <= 48 : null,
    top: log?.scrollTop ?? null,
  };
});
const open = async (ui, key) => {
  await ui.page.locator(`[data-session-row="${ui.state.all[key].summary.id}"]`).click();
  await sleep(600);
};
const box = (page) => page.getByRole('textbox', { name: 'Instruksi' });

async function fresh(browser, options = {}) {
  const state = c.fixtures();
  const ui = await c.comms(browser, { state, ...options });
  await ui.start();
  await ui.page.waitForSelector('[data-session-row]', { timeout: 10000 }).catch(() => {});
  return ui;
}

(async () => {
  const server = c.serve();
  const browser = await c.chrome();
  const errors = [];
  try {
    await sleep(2000);

    // 1. From a character in the Office to the conversation of that session.
    {
      const ui = await fresh(browser);
      const { page, state } = ui;
      await open(ui, 'finished');
      await page.getByRole('tab', { name: /Office/ }).first().click();
      await page.waitForSelector('[data-character]');
      await sleep(2500);
      const target = state.all.asking.summary.id;
      await page.locator(`[data-character="${target}"]`).click({ force: true });
      await page.locator('[data-agent-card]').getByRole('button', { name: 'Buka percakapan' }).click();
      await sleep(900);
      const row = await page.locator('[aria-current="true"][data-session-row]').getAttribute('data-session-row');
      check('1. Office opens the conversation of the chosen session', row === target, row ?? 'none');
      check('1. and it shows what that session is waiting for', (await pane(page)).text.includes('Saya perlu mengubah berkas sesi.'));
      const office = await page.getByRole('tab', { name: /Office/ }).first().click().then(() => sleep(700)).then(() => page.locator('aside [data-conversation]').innerText());
      check('1. Office and Comms tell the same of the session', office.includes('Saya perlu mengubah berkas sesi.') && office.includes('menunggu izin'));
      errors.push(...ui.errors);
      await ui.context.close();
    }

    // 2. and 10. Switching sessions, and a draft of its own for each, also over a reload.
    {
      const ui = await fresh(browser);
      const { page } = ui;
      await open(ui, 'finished');
      await box(page).fill('draf untuk sesi lima');
      await open(ui, 'broken');
      check('2. another session shows only its own conversation', (await pane(page)).text.includes('Lint menemukan 3 galat') && !(await pane(page)).text.includes('Ringkasan perubahan'));
      check('10. another session has its own empty draft', (await box(page).inputValue()) === '');
      await box(page).fill('draf delapan');
      await open(ui, 'finished');
      check('10. the draft is still there after switching back', (await box(page).inputValue()) === 'draf untuk sesi lima');
      await page.reload();
      await page.waitForSelector('[data-session-row]');
      await sleep(900);
      check('10. and after a reload', (await box(page).inputValue()) === 'draf untuk sesi lima');
      await open(ui, 'broken');
      check('10. for each session', (await box(page).inputValue()) === 'draf delapan');
      await page.getByRole('searchbox', { name: 'Cari sesi' }).fill('OpenCode 03');
      check('list: search finds one session', (await page.locator('[data-session-row]').count()) === 1);
      await page.getByRole('searchbox', { name: 'Cari sesi' }).fill('');
      await page.getByRole('button', { name: /^Perlu Anda/ }).click();
      check('list: the filter "Perlu Anda" shows the asking session', (await page.locator('[data-session-row]').count()) === 1);
      await page.getByRole('button', { name: /^Semua/ }).click();
      const queued = await page.locator(`[data-session-row="${ui.state.all.waiting.summary.id}"] [data-row-queue]`).innerText();
      check('list: the queue is marked', /antrean/i.test(queued), queued);
      errors.push(...ui.errors);
      await ui.context.close();
    }

    // 3. Sending: Shift+Enter, Enter, once only, the draft stays when the answer is lost.
    {
      const ui = await fresh(browser);
      const { page, posts, answers, state } = ui;
      await open(ui, 'finished');
      await box(page).click();
      await page.keyboard.type('baris satu');
      await page.keyboard.press('Shift+Enter');
      await page.keyboard.type('baris dua');
      check('3. Shift+Enter makes a new line and sends nothing', posts.length === 0 && (await box(page).inputValue()) === 'baris satu\nbaris dua');
      answers.push('abort');
      await page.keyboard.press('Enter');
      await sleep(900);
      check('3. a lost answer keeps the draft', (await box(page).inputValue()) === 'baris satu\nbaris dua');
      check('3. and says why, beside the composer', (await page.locator('[data-conversation-pane] [role=alert]').count()) === 1);
      let release;
      answers.push(async () => {
        await new Promise((r) => { release = r; });
        return { json: { ordinal: 5, ...state.all.finished.detail } };
      });
      await page.keyboard.press('Enter');
      await page.keyboard.press('Enter');
      await sleep(400);
      check('3. a second press while sending sends nothing more', posts.length === 2, String(posts.length));
      check('3. the same words after a lost answer carry the same request id', posts[0].body.client_request_id === posts[1].body.client_request_id);
      check('3. the instruction is what was typed', posts[1].body.prompt === 'baris satu\nbaris dua' && posts[1].path.endsWith(`/sessions/${state.all.finished.summary.id}/messages`));
      release();
      await sleep(900);
      check('3. once the server took it the field is empty', (await box(page).inputValue()) === '');
      answers.push(() => ({ status: 409, json: { error: 'RUNTIME_BUSY' } }));
      await box(page).fill('saat runtime sibuk');
      await page.keyboard.press('Enter');
      await sleep(900);
      const why = await page.locator('[data-conversation-pane] [role=alert]').innerText();
      check('3. a refusal is explained and the text stays', /Sedang digunakan pekerjaan lain/.test(why) && (await box(page).inputValue()) === 'saat runtime sibuk', why);
      errors.push(...ui.errors);
      await ui.context.close();
    }

    // 3. The answer is lost but the server has the instruction: the draft must not send it again.
    {
      const ui = await fresh(browser);
      const { page, posts, answers, state } = ui;
      await open(ui, 'finished');
      state.arrived = true;
      answers.push('abort');
      await box(page).fill('deploy sekali saja');
      await page.keyboard.press('Enter');
      await box(page).click();
      await page.keyboard.press('Enter');
      await sleep(1500);
      await page.keyboard.press('Enter');
      await sleep(600);
      check('3. an instruction the server turns out to have is not left to be sent again', (await box(page).inputValue()) === '' && posts.length === 1, `${posts.length} posts, draft "${await box(page).inputValue()}"`);
      errors.push(...ui.errors);
      await ui.context.close();
    }

    // 4., 9. and 11. Streaming, a long conversation, reconnection and reload.
    {
      const ui = await fresh(browser);
      const { page, state, stream } = ui;
      const s = state.all.running;
      await open(ui, 'running');
      const before = await pane(page);
      check('4. a running answer is marked as arriving', before.streaming === 1);
      stream(s, toolOk('call_run_test', '12 lulus'));
      stream(s, say('r2', 'Uji selesai. '));
      stream(s, say('r2', 'Semuanya lulus.'));
      await sleep(600);
      const after = await pane(page);
      check('4. the answer grows while it runs', after.text.includes('Uji selesai. Semuanya lulus.') && after.atEnd, `atEnd=${after.atEnd}`);
      await page.locator('[data-conversation]').evaluate((e) => { e.scrollTop = 0; });
      await sleep(400);
      stream(s, say('r3', 'Saya lanjutkan ke berkas berikutnya.', 1));
      await sleep(600);
      const held = await pane(page);
      check('11. reading the history, the view stays where it is', held.top === 0, `top=${held.top}`);
      const more = page.getByRole('button', { name: 'Pesan baru' });
      check('11. and says there is something new', await more.isVisible());
      await page.screenshot({ path: `${c.OUT}/11-new-message-indicator.png` });
      await more.click();
      await sleep(400);
      check('11. pressing it goes to the end', (await pane(page)).atEnd && !(await more.isVisible()));

      const counts = async () => { const p = await pane(page); return `${p.users}/${p.agents}/${p.text.split('Uji selesai.').length - 1}`; };
      const was = await counts();
      ui.dropStreams();
      await sleep(2500);
      check('9. a reconnection shows nothing twice and loses nothing', (await counts()) === was, `${was} -> ${await counts()}`);
      ui.drop();
      await sleep(2500);
      check('9. the same when the list stream reconnects', (await counts()) === was);
      await open(ui, 'finished');
      await open(ui, 'running');
      check('9. leaving the session and returning keeps the running answer', (await counts()) === was);
      await page.reload();
      await page.waitForSelector('[data-conversation] [data-message="agent"]');
      await sleep(1200);
      check('9. a reload shows each message once', (await counts()) === was, `${was} -> ${await counts()}`);

      // Back to a running answer at the place that was left, not at the end.
      for (let i = 0; i < 40; i++) stream(s, say('r4', `Baris tambahan ${i}.\n\n`, 2));
      await sleep(700);
      await page.locator('[data-conversation]').evaluate((e) => { e.scrollTop = e.scrollHeight - e.clientHeight - 200; });
      await sleep(300);
      const left = (await pane(page)).top;
      await open(ui, 'finished');
      await open(ui, 'running');
      const back = await pane(page);
      check('11. a running conversation is shown again where it was left', Math.abs(back.top - left) < 5 && !(await more.isVisible()), `${left} -> ${back.top}`);
      await open(ui, 'longTalk');
      const long = await pane(page);
      check('11. a long conversation opens at its newest end', long.users === 14 && long.atEnd, `${long.users} instructions, atEnd=${long.atEnd}`);
      await page.screenshot({ path: `${c.OUT}/11-long-conversation.png` });
      await page.locator('[data-conversation]').evaluate((e) => { e.scrollTop = 300; });
      await sleep(300);
      await open(ui, 'finished');
      await open(ui, 'longTalk');
      check('11. each conversation keeps the place it was left at', Math.abs((await pane(page)).top - 300) < 5, String((await pane(page)).top));
      errors.push(...ui.errors);
      await ui.context.close();
    }

    // 5. and 6. Code blocks and tools.
    {
      const ui = await fresh(browser, { permissions: ['clipboard-read', 'clipboard-write'] });
      const { page } = ui;
      await open(ui, 'finished');
      const block = page.locator('[data-code-block]').last();
      await block.getByRole('button', { name: 'Salin' }).click();
      const copied = await page.evaluate(() => navigator.clipboard.readText());
      check('5. the copy button copies the code exactly', copied.startsWith('export function requireSession') && copied.trimEnd().endsWith('}') && !copied.includes('```'), JSON.stringify(copied.slice(0, 40)));
      check('5. Markdown is shown as headings, lists and tables', (await page.locator('[data-conversation] table').count()) >= 1 && !(await pane(page)).text.includes('## Ringkasan'));
      await block.scrollIntoViewIfNeeded();
      await page.screenshot({ path: `${c.OUT}/05-code-block.png` });
      await open(ui, 'broken');
      const tools = page.locator('[data-conversation] [data-tools]');
      check('6. a failed tool is shown as failed, without a green check', (await tools.getAttribute('data-tools')) === 'failed');
      const row = page.locator('[data-tool-status="failed"] button');
      await row.click();
      check('6. opening it shows what it answered', (await page.locator('[data-tool-status="failed"] pre').innerText()).includes('exit code 2'));
      await tools.locator('button').first().click();
      check('6. and it can be folded away', (await page.locator('[data-tool-status]').count()) === 0);
      await open(ui, 'running');
      check('6. a running tool says so', (await page.locator('[data-tool-status="running"]').count()) === 1);
      await page.screenshot({ path: `${c.OUT}/06-tool-running.png` });
      await open(ui, 'finished');
      await page.locator('[data-tools] button').last().click();
      await page.screenshot({ path: `${c.OUT}/06-tool-done.png` });
      errors.push(...ui.errors);
      await ui.context.close();
    }

    // 7. Allow and reject.
    for (const [label, decision] of [['Izinkan sekali', 'once'], ['Tolak', 'reject']]) {
      const ui = await fresh(browser);
      const { page, posts, answers, state } = ui;
      await open(ui, 'asking');
      check(`7. waiting for permission (${decision}): no success mark, no "berjalan"`,
        (await page.locator('[data-conversation] [data-tools]').getAttribute('data-tools')) === 'waiting' && /keputusan izin/.test((await pane(page)).block));
      if (decision === 'once') await page.screenshot({ path: `${c.OUT}/07-permission.png` });
      answers.push(() => ({ json: { ordinal: 2, ...state.all.asking.detail, pending_permissions: [] } }));
      await page.getByRole('button', { name: label }).click();
      await sleep(900);
      check(`7. "${label}" sends that decision for that request`, posts[0]?.path.endsWith('/permissions/per_fixture1/reply') && posts[0]?.body.decision === decision, JSON.stringify(posts[0]));
      errors.push(...ui.errors);
      await ui.context.close();
    }

    // 12. Failure, quota and an unknown state, honestly.
    {
      const ui = await fresh(browser);
      const { page } = ui;
      await open(ui, 'failed');
      const failed = await pane(page);
      check('12. a quota failure is said once', failed.text.split('Free usage limit reached').length === 2 && (await page.locator('[data-conversation] [data-notice]').count()) === 1);
      check('12. in words a person understands', failed.text.includes('Kuota model habis'));
      check('12. a tool cut off by the failure is not "berjalan"', (await page.locator('[data-conversation] [data-tools]').getAttribute('data-tools')) === 'interrupted');
      await page.screenshot({ path: `${c.OUT}/12-quota-failure.png` });
      await open(ui, 'unsure');
      const unsure = await pane(page);
      check('12. an unknown state is not called running', /belum pasti/.test(unsure.block) && !/sedang berjalan|sedang mengeksekusi/.test(unsure.text + unsure.block) && unsure.streaming === 0, unsure.block);
      await page.screenshot({ path: `${c.OUT}/12-unknown.png` });
      const header = await page.locator('[data-conversation-pane] h2').locator('xpath=../..').innerText();
      check('header: no technical id', !header.includes(ui.state.all.unsure.summary.id), header.replace(/\n/g, ' '));
      await page.getByRole('button', { name: 'Detail sesi' }).click();
      const panel = page.locator('[data-detail-panel]');
      check('details: the ids are folded under "Detail teknis"', !(await panel.innerText()).includes(ui.state.all.unsure.summary.id));
      await panel.getByText('Detail teknis').click();
      check('details: and are there when opened', (await panel.innerText()).includes(ui.state.all.unsure.summary.id));
      await page.screenshot({ path: `${c.OUT}/details-open.png` });
      await page.getByRole('button', { name: 'Tutup detail sesi' }).click();
      await open(ui, 'running');
      ui.state.down = true;
      ui.drop();
      await page.locator('[data-session-badge="DATA LAMA"]').first().waitFor({ timeout: 30000 });
      await sleep(800);
      const offline = await pane(page);
      check('12. with the connection gone the history stays', offline.users === 3 && offline.text.includes('uji modul sesi'));
      check('12. and nothing is claimed to still run', offline.streaming === 0 && (await page.locator('[data-tool-status="running"]').count()) === 0 && /Data lama/.test(offline.block), offline.block);
      await page.screenshot({ path: `${c.OUT}/12-disconnected.png` });
      errors.push(...ui.errors);
      await ui.context.close();
    }

    // Layout at the four sizes, and automatic accessibility rules.
    const axe = fs.readFileSync(require.resolve('axe-core/axe.min.js'), 'utf8');
    for (const [width, height] of [[1440, 900], [1280, 800], [768, 1024], [390, 844]]) {
      const size = `${width}x${height}`;
      const ui = await fresh(browser, { viewport: { width, height }, hasTouch: width < 800 });
      const { page } = ui;
      if (width < 768) {
        check(`${size}: a phone opens on the conversation, not on the list`, (await page.locator('[data-session-list]').count()) === 0 && (await page.locator('[data-conversation]').count()) === 1);
        await page.getByRole('button', { name: 'Buka daftar sesi' }).click();
        await page.screenshot({ path: `${c.OUT}/list-${size}.png` });
        await open(ui, 'finished');
        check(`${size}: choosing a session returns to the conversation`, (await page.locator('[data-session-list]').count()) === 0);
      } else {
        await open(ui, 'finished');
      }
      const m = await page.evaluate(() => {
        const log = document.querySelector('[data-conversation]').getBoundingClientRect();
        const send = document.querySelector('[data-conversation-pane] form').getBoundingClientRect();
        return { w: Math.round(log.width), h: Math.round(log.height), over: document.documentElement.scrollWidth - innerWidth, bottom: Math.round(send.bottom) };
      });
      check(`${size}: the conversation has most of the width and height`, m.w >= Math.min(width, width >= 1280 ? width * 0.6 : width * 0.6) && m.h >= height * 0.45, `${m.w}x${m.h}`);
      check(`${size}: no sideways scroll, composer in view`, m.over <= 0 && m.bottom <= height + 1, JSON.stringify(m));
      await page.addScriptTag({ content: axe });
      const found = await page.evaluate(async () => {
        const r = await window.axe.run(document.querySelector('main'), { resultTypes: ['violations'] });
        return r.violations.filter((v) => ['serious', 'critical'].includes(v.impact)).map((v) => `${v.id}:${v.nodes.length} ${v.nodes[0].target}`);
      });
      check(`${size}: no serious accessibility violation in the workspace`, found.length === 0, found.join('; '));
      await page.getByRole('button', { name: 'Detail sesi' }).click();
      await sleep(300);
      await page.screenshot({ path: `${c.OUT}/details-${size}.png` });
      await page.getByRole('button', { name: 'Tutup detail sesi' }).click();
      check(`${size}: details open and close`, (await page.locator('[data-detail-panel]').count()) === 0);
      errors.push(...ui.errors);
      await ui.context.close();
    }
    check('no page error', errors.length === 0, errors.join(' | ').slice(0, 400));
  } catch (err) {
    bad++;
    console.log('STOPPED ' + String(err.stack || err).slice(0, 900));
  } finally {
    await browser.close();
    server.kill();
    console.log(`${count - bad} of ${count} checks passed (fixtures)`);
    process.exit(bad ? 1 : 0);
  }
})();
