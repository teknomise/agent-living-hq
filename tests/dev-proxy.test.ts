// AHQ-E02.1-R1 FIX-01 regression: the Vite dev proxy must PRESERVE the browser
// Host header. The Control Plane CSRF check requires Origin == Host; with
// `changeOrigin:true` the proxy rewrote Host to the upstream authority and every
// cookie-authenticated mutation failed with 403 CSRF_FAILED.
//
// This test boots the REAL Vite dev server with the repo's own vite.config.ts
// (programmatic createServer) against a stub upstream that records exactly what
// the proxy forwards. It does not weaken or bypass any CSRF check.
import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { AddressInfo } from 'node:net';
import { createServer, type ViteDevServer } from 'vite';

interface Seen {
  method?: string;
  url?: string;
  host?: string;
  origin?: string;
  cookie?: string;
  csrf?: string;
}

let upstream: http.Server;
let vite: ViteDevServer;
let vitePort = 0;
let cacheDir = '';
const seen: Seen[] = [];
const prevCp = process.env.AHQ_CP_URL;

before(async () => {
  upstream = http.createServer((req, res) => {
    seen.push({
      method: req.method,
      url: req.url,
      host: req.headers.host,
      origin: req.headers.origin as string | undefined,
      cookie: req.headers.cookie,
      csrf: req.headers['x-ahq-csrf'] as string | undefined,
    });
    res.setHeader('content-type', 'application/json');
    res.end('{"ok":true}');
  });
  await new Promise<void>((r) => upstream.listen(0, '127.0.0.1', r));
  const upstreamPort = (upstream.address() as AddressInfo).port;

  process.env.AHQ_CP_URL = `http://127.0.0.1:${upstreamPort}`;
  cacheDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ahq-vite-cache-'));
  vite = await createServer({
    logLevel: 'silent',
    cacheDir,
    optimizeDeps: { noDiscovery: true, include: [] },
    server: { port: 0, host: '127.0.0.1', hmr: false, watch: null },
  });
  await vite.listen();
  vitePort = (vite.httpServer!.address() as AddressInfo).port;
});

after(async () => {
  await vite?.close();
  await new Promise<void>((r) => upstream?.close(() => r()));
  if (prevCp === undefined) delete process.env.AHQ_CP_URL;
  else process.env.AHQ_CP_URL = prevCp;
  if (cacheDir) fs.rmSync(cacheDir, { recursive: true, force: true });
});

function call(
  method: string,
  pathName: string,
  headers: Record<string, string>,
): Promise<number> {
  return new Promise((resolve, reject) => {
    const req = http.request(
      { host: '127.0.0.1', port: vitePort, method, path: pathName, headers },
      (res) => {
        res.resume();
        res.on('end', () => resolve(res.statusCode ?? 0));
      },
    );
    req.on('error', reject);
    req.end();
  });
}

// The exact rule enforced by the Control Plane (origin_ok in agent-hq-server.rs).
function controlPlaneAcceptsOrigin(origin: string | undefined, host: string | undefined): boolean {
  if (origin === undefined) return true;
  if (host === undefined) return false;
  const authority = origin.replace(/^https?:\/\//, '');
  return authority === host;
}

test('proxy forwards the browser Host unchanged so Origin == Host reaches the Control Plane', async () => {
  const browserOrigin = `http://127.0.0.1:${vitePort}`;
  const status = await call('PUT', '/api/me/workspace', {
    origin: browserOrigin,
    cookie: 'ahq_session=synthetic',
    'x-ahq-csrf': '1',
    'content-type': 'application/json',
  });
  assert.equal(status, 200);
  const last = seen.at(-1)!;
  assert.equal(last.method, 'PUT');
  assert.equal(last.url, '/me/workspace', '/api prefix must be stripped');
  assert.equal(
    last.host,
    `127.0.0.1:${vitePort}`,
    `proxy rewrote Host to ${last.host} (changeOrigin must be false)`,
  );
  assert.equal(last.origin, browserOrigin, 'Origin must pass through untouched');
  assert.equal(last.cookie, 'ahq_session=synthetic');
  assert.equal(last.csrf, '1');
  assert.ok(
    controlPlaneAcceptsOrigin(last.origin, last.host),
    'Control Plane Origin/Host rule would reject this proxied request',
  );
});

test('a foreign Origin stays foreign through the proxy (CSRF protection not weakened)', async () => {
  await call('POST', '/api/workspaces', {
    origin: 'http://evil.example',
    cookie: 'ahq_session=synthetic',
    'x-ahq-csrf': '1',
  });
  const last = seen.at(-1)!;
  assert.equal(last.origin, 'http://evil.example', 'proxy must not rewrite a foreign Origin');
  assert.equal(
    controlPlaneAcceptsOrigin(last.origin, last.host),
    false,
    'a foreign Origin would be accepted: the proxy is masking cross-site requests',
  );
});

test('vite.config.ts keeps the safe proxy settings', () => {
  // Inspect code only: strip full-line comments (the explanation mentions the old value).
  const src = fs
    .readFileSync(path.join(process.cwd(), 'vite.config.ts'), 'utf8')
    .split('\n')
    .filter((line) => !/^\s*\/\//.test(line))
    .join('\n');
  assert.match(src, /changeOrigin:\s*false/, 'changeOrigin must stay false');
  assert.doesNotMatch(src, /changeOrigin:\s*true/);
  assert.doesNotMatch(src, /rewriteWsOrigin/, 'rewriteWsOrigin opens the proxy to CSRF');
});
