// AHQ-E02.1-R1 regression tests for FIX-02 (no seeded identity/activity),
// FIX-03 (no fake LIVE) and FIX-04 (Attention Center closed by default).
// These render the REAL components (react-dom/server) with real props.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { createElement, type ComponentProps } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { UnifiedHUD } from '../src/components/UnifiedHUD';
import { OfficeFloorplan } from '../src/components/OfficeFloorplan';
import { SecondaryViews } from '../src/components/SecondaryViews';
import { DEMO_WORKSPACE_SEED } from '../src/data/demoData';
import {
  accountFromPrincipal,
  cloneDataset,
  countConnectedSessions,
  createEmptyDataset,
} from '../src/lib/workspace';
import { backendStatusFrom } from '../src/lib/api';
import type { AgentSession } from '../src/types/agentHq';
import type { ServerSession } from '../src/lib/api';

const noop = () => {};
const OWNER = accountFromPrincipal('owner');

function hudProps(
  over: Partial<ComponentProps<typeof UnifiedHUD>> = {},
): ComponentProps<typeof UnifiedHUD> {
  return {
    topSection: 'command-center',
    onChangeTopSection: noop,
    orgTab: 'overview',
    onChangeOrgTab: noop,
    workspaceTab: 'office',
    onChangeWorkspaceTab: noop,
    account: OWNER,
    backendStatus: 'ok',
    sessions: [],
    activeSessionId: '',
    onSelectSession: noop,
    attentionRequests: [],
    selectedRequestId: null,
    attentionOpen: false,
    onToggleAttention: noop,
    onCloseAttention: noop,
    onSelectAttentionRequest: noop,
    onViewAllRequests: noop,
    workItems: [],
    onSelectWorkItem: noop,
    tasks: [],
    onSelectRoomAndSession: noop,
    onResetLayout: noop,
    splitView: true,
    onSetOfficeLayoutMode: noop,
    inspectorOpen: true,
    onToggleInspector: noop,
    expandedPopout: false,
    onTogglePopout: noop,
    commNavigatorOpen: true,
    onToggleCommNavigator: noop,
    onFocusConversationOnly: noop,
    multiAgentLayout: 'quad',
    onChangeMultiAgentLayout: noop,
    multiAgentNavigatorOpen: true,
    onToggleMultiAgentNavigator: noop,
    multiAgentInspectorOpen: false,
    onToggleMultiAgentInspector: noop,
    onOpenAddSessionPicker: noop,
    ...over,
  };
}

function officeProps(
  records: ServerSession[],
): ComponentProps<typeof OfficeFloorplan> {
  return {
    selectedRoom: 'waiting',
    onSelectRoom: noop,
    activeFloor: 'all',
    onChangeFloor: noop,
    records,
    link: 'live',
    activeSessionId: '',
    onSelectSession: noop,
    onOpenCommunication: noop,
    onOpenAttention: noop,
    workItems: [],
  };
}

const FORBIDDEN = [
  'risdyanto',
  'Risdyanto',
  'agent-hq #9ab1',
  '49ab1',
  'Claude · agent-hq',
  'MrE',
  'EIFS',
];

function assertNoSeededIdentity(html: string, where: string) {
  for (const needle of FORBIDDEN) {
    assert.ok(!html.includes(needle), `${where} still renders seeded text "${needle}"`);
  }
}

/* ---------- helpers ---------- */

test('accountFromPrincipal uses only the authenticated principal', () => {
  const a = accountFromPrincipal('owner');
  assert.equal(a.username, 'owner');
  assert.equal(a.personName, 'owner');
  assert.equal(a.accountId, 'owner');
  assert.ok(!/risdyanto/i.test(JSON.stringify(a)));
});

test('createEmptyDataset has no sessions, requests, work items, evidence or tasks', () => {
  const d = createEmptyDataset(OWNER);
  assert.deepEqual(d.sessions, []);
  assert.deepEqual(d.attentionRequests, []);
  assert.deepEqual(d.workItems, []);
  assert.deepEqual(d.evidenceRecords, []);
  assert.deepEqual(d.tasks, []);
  assert.equal(d.account.username, 'owner');
});

test('countConnectedSessions ignores historical and disconnected sessions', () => {
  const seed = cloneDataset(DEMO_WORKSPACE_SEED);
  assert.equal(countConnectedSessions([]), 0);
  const base = seed.sessions[0];
  assert.equal(countConnectedSessions([{ ...base, status: 'historical' }]), 0);
  assert.equal(countConnectedSessions([{ ...base, status: 'disconnected' }]), 0);
  assert.equal(countConnectedSessions([{ ...base, status: 'live' }]), 1);
});

test('backendStatusFrom distinguishes ok / degraded / unreachable', () => {
  assert.equal(backendStatusFrom({ status: 'ok', journal: true }), 'ok');
  assert.equal(backendStatusFrom({ status: 'ok', journal: false }), 'degraded');
  assert.equal(backendStatusFrom({ status: 'error', journal: true }), 'degraded');
  assert.equal(backendStatusFrom(null), 'unreachable');
});

/* ---------- FIX-03: LIVE ---------- */

test('HUD shows NO LIVE badge when there is no actual session (backend ok)', () => {
  const html = renderToStaticMarkup(createElement(UnifiedHUD, hudProps()));
  assert.ok(!/>LIVE</.test(html), 'LIVE badge rendered without any session');
  assert.ok(!html.includes('Live runtime stream'), 'live aria label rendered without session');
  assert.ok(html.includes('BACKEND OK'), 'separate backend indicator missing');
});

test('HUD backend indicator never claims LIVE or an agent, in every backend state', () => {
  for (const [status, label] of [
    ['ok', 'BACKEND OK'],
    ['degraded', 'BACKEND DEGRADED'],
    ['unreachable', 'BACKEND DOWN'],
  ] as const) {
    const html = renderToStaticMarkup(createElement(UnifiedHUD, hudProps({ backendStatus: status })));
    assert.ok(html.includes(label), `${status}: indicator "${label}" missing`);
    assert.ok(!/>LIVE</.test(html), `${status}: LIVE badge rendered without a session`);
  }
});

test('HUD shows LIVE only when a session is actually connected', () => {
  const seed = cloneDataset(DEMO_WORKSPACE_SEED);
  const withLive = renderToStaticMarkup(
    createElement(UnifiedHUD, hudProps({ sessions: [{ ...seed.sessions[0], status: 'live' }] })),
  );
  assert.ok(/>LIVE</.test(withLive), 'LIVE badge missing although a session is connected');
  const onlyHistorical = renderToStaticMarkup(
    createElement(
      UnifiedHUD,
      hudProps({ sessions: [{ ...seed.sessions[0], status: 'historical' }] }),
    ),
  );
  assert.ok(!/>LIVE</.test(onlyHistorical), 'LIVE badge rendered for a historical session');
});

/* ---------- FIX-04: Attention Center ---------- */

test('Attention Center popover is not rendered by default and opens by interaction state', () => {
  const closed = renderToStaticMarkup(createElement(UnifiedHUD, hudProps()));
  assert.ok(!closed.includes('Close Attention Center'), 'popover rendered while closed');
  const open = renderToStaticMarkup(createElement(UnifiedHUD, hudProps({ attentionOpen: true })));
  assert.ok(open.includes('Close Attention Center'), 'popover does not open when requested');
  assert.ok(!open.includes('Permission required'), 'fabricated pending request shown');
});

test('App starts with the Attention Center closed and no seeded selection (source guard)', () => {
  const app = fs.readFileSync(path.join(process.cwd(), 'src/App.tsx'), 'utf8');
  assert.match(app, /\[attentionOpen, setAttentionOpen\]\s*=\s*useState<boolean>\(false\)/);
  assert.match(app, /\[selectedRequestId, setSelectedRequestId\]\s*=\s*useState<string \| null>\(null\)/);
  // E03: after a reload the selection is restored from sessionStorage (an id only); the
  // session itself always comes from the server, so nothing is seeded.
  assert.match(app, /\[activeSessionId, setActiveSessionId\]\s*=\s*useState<string>\(\(\) => readUiState\(\)\.sessionId \?\? ''\)/);
  assert.doesNotMatch(app, /demoData|DEMO_WORKSPACE_SEED/, 'App must not use the seeded dataset');
});

/* ---------- FIX-02: seeded identity / activity ---------- */

test('Office with no sessions renders the standby artwork and no seeded identity', () => {
  const html = renderToStaticMarkup(createElement(OfficeFloorplan, officeProps([])));
  assertNoSeededIdentity(html, 'Office (standby)');
  assert.ok(!html.includes('claude-waiting.png') && !html.includes('data-character'), 'walking Claude sprite rendered without a session');
  assert.ok(html.includes('office-floorplan-standby.png'), 'standby artwork not used');
  assert.ok(!html.includes('office-floorplan-clean.png'), 'approved artwork with baked-in activity still used');
});

test('Office characters are data-driven: a real waiting session produces its own label', () => {
  const waiting: ServerSession = {
    id: 'ses-7f3a0001', workspace_id: 'w1', workspace_name: 'ws', runtime: 'opencode',
    native_session_id: null, model: null, status: 'queued', title: 'kerja', created_ms: 1,
    last_activity_ms: Date.now(), event_cursor: 0, attention: [],
  };
  const html = renderToStaticMarkup(createElement(OfficeFloorplan, officeProps([waiting])));
  assert.ok(html.includes('data-variant=') && html.includes('hq-upper'), 'sprite missing for a real waiting session');
  assert.ok(html.includes('OpenCode 7F3A, Mengantre'), 'label not derived from the session');
  assert.ok(html.includes('data-room="waiting"'));
});

test('HUD with the authenticated account renders no seeded identity', () => {
  const html = renderToStaticMarkup(createElement(UnifiedHUD, hudProps()));
  assertNoSeededIdentity(html, 'HUD');
  assert.ok(html.includes('owner'), 'authenticated principal not shown');
});

test('Organization view shows the authenticated user and no invented departments', () => {
  const html = renderToStaticMarkup(
    createElement(SecondaryViews, {
      mode: 'organization',
      sessions: [],
      attentionRequests: [],
      onJumpToSession: noop,
      onSelectAttentionRequest: noop,
      currentUsername: 'owner',
    }),
  );
  assertNoSeededIdentity(html, 'Organization');
  assert.ok(html.includes('owner'));
  assert.ok(!html.includes('Security &amp; Auth') && !html.includes('Core Engineering'));
});

test('no source file outside the demo fixture contains seeded identity text', () => {
  const root = path.join(process.cwd(), 'src');
  const offenders: string[] = [];
  const walk = (dir: string) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (/\.(ts|tsx|css|html)$/.test(entry.name)) {
        if (full.endsWith(path.join('data', 'demoData.ts'))) continue;
        const text = fs.readFileSync(full, 'utf8');
        for (const needle of FORBIDDEN) {
          if (text.includes(needle)) offenders.push(`${path.relative(root, full)}: ${needle}`);
        }
      }
    }
  };
  walk(root);
  assert.deepEqual(offenders, [], `seeded identity text left in source: ${offenders.join('; ')}`);
});

test('standby artwork is a separate derived asset; the approved original is untouched', () => {
  const dir = path.join(process.cwd(), 'public/assets');
  const original = fs.readFileSync(path.join(dir, 'office-floorplan-clean.png'));
  const standby = fs.readFileSync(path.join(dir, 'office-floorplan-standby.png'));
  assert.notDeepEqual(original, standby);
  // PNG signature + same dimensions (924x537) as the approved artwork.
  for (const png of [original, standby]) {
    assert.equal(png.subarray(1, 4).toString('ascii'), 'PNG');
    assert.equal(png.readUInt32BE(16), 924);
    assert.equal(png.readUInt32BE(20), 537);
  }
});

/* ---------- AHQ-E02.1-R1 final artwork closure: figures + baked-in frame ---------- */

// Minimal 8-bit RGB/RGBA non-interlaced PNG decoder (node:zlib only, no dependency).
function decodePng(buf: Buffer): { w: number; h: number; bpp: number; px: Buffer } {
  const w = buf.readUInt32BE(16);
  const h = buf.readUInt32BE(20);
  assert.equal(buf[24], 8, 'bit depth');
  const bpp = buf[25] === 6 ? 4 : buf[25] === 2 ? 3 : 0;
  assert.ok(bpp, 'colour type must be RGB or RGBA');
  assert.equal(buf[28], 0, 'interlaced PNG not supported');
  const idat: Buffer[] = [];
  for (let o = 8; o < buf.length; ) {
    const len = buf.readUInt32BE(o);
    if (buf.subarray(o + 4, o + 8).toString('ascii') === 'IDAT') idat.push(buf.subarray(o + 8, o + 8 + len));
    o += 12 + len;
  }
  const raw = zlib.inflateSync(Buffer.concat(idat));
  const stride = w * bpp;
  const px = Buffer.alloc(h * stride);
  for (let y = 0; y < h; y++) {
    const f = raw[y * (stride + 1)];
    for (let i = 0; i < stride; i++) {
      const x = raw[y * (stride + 1) + 1 + i];
      const a = i >= bpp ? px[y * stride + i - bpp] : 0;
      const b = y > 0 ? px[(y - 1) * stride + i] : 0;
      const c = y > 0 && i >= bpp ? px[(y - 1) * stride + i - bpp] : 0;
      let v = x;
      if (f === 1) v = x + a;
      else if (f === 2) v = x + b;
      else if (f === 3) v = x + ((a + b) >> 1);
      else if (f === 4) {
        const p = a + b - c;
        const pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
        v = x + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
      }
      px[y * stride + i] = v & 255;
    }
  }
  return { w, h, bpp, px };
}

function rect(png: ReturnType<typeof decodePng>, x0: number, y0: number, x1: number, y1: number) {
  const out: number[][] = [];
  for (let y = y0; y <= y1; y++)
    for (let x = x0; x <= x1; x++) {
      const o = (y * png.w + x) * png.bpp;
      out.push([png.px[o], png.px[o + 1], png.px[o + 2]]);
    }
  return out;
}

const isGold = (p: number[]) => p[0] > 225 && p[1] > 170 && p[2] < 170 && p[0] - p[2] > 90;

test('standby artwork carries no baked-in selection frame around Waiting Area', () => {
  const dir = path.join(process.cwd(), 'public/assets');
  const standby = decodePng(fs.readFileSync(path.join(dir, 'office-floorplan-standby.png')));
  const original = decodePng(fs.readFileSync(path.join(dir, 'office-floorplan-clean.png')));
  const bands: [number, number, number, number][] = [
    [480, 340, 745, 362], // top
    [480, 508, 745, 524], // bottom
    [480, 340, 502, 524], // left
    [726, 340, 745, 524], // right
  ];
  for (const [x0, y0, x1, y1] of bands) {
    const gold = rect(standby, x0, y0, x1, y1).filter(isGold).length;
    assert.equal(gold, 0, `gold frame pixels left in band ${x0},${y0}-${x1},${y1}`);
  }
  // control: the approved original does contain the frame (so the check can fail)
  const origGold = bands.reduce((n, [x0, y0, x1, y1]) => n + rect(original, x0, y0, x1, y1).filter(isGold).length, 0);
  assert.ok(origGold > 200, 'control failed: original has no gold frame pixels');
});

test('standby artwork has no human figures in the Development Room desk row', () => {
  const dir = path.join(process.cwd(), 'public/assets');
  const standby = decodePng(fs.readFileSync(path.join(dir, 'office-floorplan-standby.png')));
  const original = decodePng(fs.readFileSync(path.join(dir, 'office-floorplan-clean.png')));
  assert.equal(standby.w, 924);
  assert.equal(standby.h, 537);
  // [x0,y0,x1,y1] of the four seated workers and the standing lead (torso/head zone)
  const figures: [number, number, number, number][] = [
    [504, 296, 519, 312],
    [550, 296, 563, 312],
    [594, 296, 607, 311],
    [683, 296, 695, 312],
    [638, 288, 654, 309],
  ];
  // Figures are skin / hair / clothing colours; the room wall here is blue-grey. Count warm or
  // green-saturated pixels (a human figure's colours) inside each former figure zone.
  const figureLike = (p: number[]) =>
    (p[0] > p[2] + 22 && p[0] > p[1] + 8) || (p[1] > p[0] + 30 && p[1] > p[2] + 10);
  for (const [x0, y0, x1, y1] of figures) {
    const after = rect(standby, x0, y0, x1, y1).filter(figureLike).length;
    const before = rect(original, x0, y0, x1, y1).filter(figureLike).length;
    assert.equal(after, 0, `figure-coloured pixels remain in zone ${x0},${y0}`);
    assert.ok(before > 15, `control failed: original has no figure at ${x0},${y0}`);
  }
});

test('Office renders exactly one dynamic selection frame, on the room that is selected', () => {
  const count = (html: string) => (html.match(/stroke="#FFC83D"/g) ?? []).length;
  for (const room of ['waiting', 'development'] as const) {
    const html = renderToStaticMarkup(
      createElement(OfficeFloorplan, { ...officeProps([]), selectedRoom: room }),
    );
    assert.equal(count(html), 1, `${room}: expected exactly one selection frame`);
  }
  const wait = renderToStaticMarkup(createElement(OfficeFloorplan, officeProps([])));
  const dev = renderToStaticMarkup(
    createElement(OfficeFloorplan, { ...officeProps([]), selectedRoom: 'development' }),
  );
  const frameRect = (h: string) => /<rect x="(\d+)" y="(\d+)"[^>]*filter="url\(#amberSelectionGlow\)"/.exec(h)?.slice(1, 3).join(',');
  assert.ok(frameRect(wait), 'no frame rect for Waiting Area');
  assert.ok(frameRect(dev), 'no frame rect for Development Room');
  assert.notEqual(frameRect(wait), frameRect(dev), 'frame did not move with the selection');
});
