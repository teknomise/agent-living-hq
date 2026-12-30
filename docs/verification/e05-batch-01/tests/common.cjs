// What both browser scripts share: Chrome, the API through the page, and hooks that record what the
// page shows and asks of the browser (notifications, sockets, when Needs You changed).
const { chromium } = require('playwright-core');
const { execFileSync } = require('child_process');
const C = process.env.AHQ_C;
const sh = (cmd) => execFileSync('docker', ['exec', C, 'sh', '-c', cmd], { encoding: 'utf8' }).trim();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const INIT = () => {
  window.__notes = [];
  window.__sockets = [];
  window.__needs = [];
  const Real = window.Notification;
  // Records every call and still makes the real notification.
  window.Notification = class extends Real {
    constructor(title, options) {
      super(title, options);
      window.__notes.push({ title, body: options?.body, tag: options?.tag, at: Date.now(), ref: this });
    }
  };
  const Socket = window.WebSocket;
  window.WebSocket = class extends Socket {
    constructor(url, protocols) {
      super(url, protocols);
      if (String(url).includes('/ws/workspace')) window.__sockets.push(this);
    }
  };
  let last = null;
  new MutationObserver(() => {
    const label = document.querySelector('[aria-label^="Needs you ("]')?.getAttribute('aria-label');
    const n = label ? Number(label.match(/\((\d+)/)[1]) : null;
    if (n !== null && n !== last) {
      last = n;
      window.__needs.push({ n, at: Date.now() });
    }
  }).observe(document, { subtree: true, childList: true, attributes: true });
};

async function open(viewport = { width: 1440, height: 900 }, scale = 2) {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] });
  const context = await browser.newContext({ viewport, deviceScaleFactor: scale });
  await context.grantPermissions(['notifications'], { origin: 'http://127.0.0.1:3919' });
  await context.addInitScript(INIT);
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  const api = (m, p, body) => page.evaluate(async ([m, p, body]) => {
    const t0 = performance.now();
    const r = await fetch('/api' + p, { method: m, credentials: 'include', headers: { 'content-type': 'application/json', 'x-ahq-csrf': '1' }, body: body ? JSON.stringify(body) : undefined });
    const text = await r.text();
    let parsed = null;
    try { parsed = JSON.parse(text); } catch { /* none */ }
    return { status: r.status, body: parsed, ms: performance.now() - t0, bytes: text.length };
  }, [m, p, body]);
  const ready = () => page.waitForSelector('select[aria-label=Workspace]', { timeout: 30000 });
  const signIn = async () => {
    await page.goto('http://127.0.0.1:3919/');
    await page.fill('input[autocomplete=username]', 'owner');
    await page.fill('input[type=password]', 'r4-synthetic-owner-pass');
    await page.click('button[type=submit]');
    await ready();
  };
  const needs = (n, timeout = 60000) => page.locator(`[aria-label="Needs you (${n} unresolved)"]`).first().waitFor({ timeout });
  const until = async (what, fn, ms = 180000, step = 300) => {
    for (const t0 = Date.now(); Date.now() - t0 < ms;) {
      const v = await fn().catch(() => null);
      if (v) return v;
      await sleep(step);
    }
    throw new Error('timeout ' + what);
  };
  return { browser, context, page, errors, api, ready, signIn, needs, until };
}

module.exports = { open, sh, sleep };
