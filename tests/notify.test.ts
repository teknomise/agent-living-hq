import test from 'node:test';
import assert from 'node:assert/strict';
import { AttentionNotifier, type NotifyContext } from '../src/lib/notify';
import type { ServerAttentionItem } from '../src/lib/api';

function item(id: string, over: Partial<ServerAttentionItem> = {}): ServerAttentionItem {
  return {
    id, kind: 'permission', state: 'OPEN', reason: 'Runtime meminta izin: rm -rf /secret',
    detail: { action: 'shell', resources: ['rm -rf /secret --token=abc'] },
    actions: ['approve_once', 'reject'], session_id: `ses-${id}`, attempt_id: 'a', native_request_id: id,
    created_ms: 1, resolved_ms: null, resolved_by: null, decision: null, ...over,
  };
}

function setup(seen: string[] = []) {
  const shown: { title: string; body: string; tag: string; click: () => void; closed: boolean }[] = [];
  const opened: string[] = [];
  let beeps = 0;
  let stored = [...seen];
  const notifier = new AttentionNotifier({
    load: () => stored,
    save: (ids) => { stored = ids; },
    show: (title, body, tag, click) => {
      const n = { title, body, tag, click, closed: false };
      shown.push(n);
      return { close: () => { n.closed = true; } };
    },
    beep: () => { beeps++; },
    open: (i) => opened.push(i.session_id),
  });
  return { notifier, shown, opened, beeps: () => beeps, stored: () => stored };
}

const away: NotifyContext = { enabled: true, muted: false, hidden: true, permission: 'granted' };
const name = () => 'proyek-a';

test('T19 one request is notified once, also across a reload', () => {
  const first = setup();
  first.notifier.update([item('1')], name, away);
  first.notifier.update([item('1')], name, away);
  first.notifier.update([item('1', { state: 'ACKNOWLEDGED' })], name, away);
  assert.equal(first.shown.length, 1);
  assert.equal(first.shown[0].tag, '1');
  const reloaded = setup(first.stored());
  reloaded.notifier.update([item('1')], name, away);
  assert.equal(reloaded.shown.length, 0);
});

test('two requests are two notifications', () => {
  const s = setup();
  s.notifier.update([item('1'), item('2')], name, away);
  assert.equal(s.shown.length, 2);
});

test('the text names the workspace and the kind, never the command or the reason', () => {
  const s = setup();
  s.notifier.update([item('1'), item('2', { kind: 'failure' })], name, away);
  for (const n of s.shown) {
    const text = `${n.title} ${n.body}`;
    assert.match(text, /proyek-a/);
    assert.doesNotMatch(text, /rm -rf|secret|token/);
  }
});

test('nothing is shown while the tab is in front, or without permission', () => {
  for (const ctx of [{ ...away, hidden: false }, { ...away, permission: 'denied' as const }, { ...away, enabled: false }]) {
    const s = setup();
    s.notifier.update([item('1')], name, ctx);
    assert.equal(s.shown.length, 0);
  }
});

test('T20 clicking opens the session that asks', () => {
  const s = setup();
  s.notifier.update([item('1'), item('2')], name, away);
  s.shown[1].click();
  assert.deepEqual(s.opened, ['ses-2']);
});

test('T21 mute silences, unmute sounds again', () => {
  const s = setup();
  s.notifier.update([item('1')], name, { ...away, muted: true });
  assert.equal(s.beeps(), 0);
  s.notifier.update([item('1'), item('2')], name, away);
  assert.equal(s.beeps(), 1);
});

test('what is over closes its notification and is not said again', () => {
  const s = setup();
  s.notifier.update([item('1')], name, away);
  s.notifier.update([item('1', { state: 'RESOLVED' })], name, away);
  assert.equal(s.shown[0].closed, true);
  s.notifier.update([item('1', { state: 'RESOLVED' })], name, away);
  assert.equal(s.shown.length, 1);
});

test('what cannot be answered now is not notified until it can', () => {
  const s = setup();
  s.notifier.update([item('1', { state: 'UNVERIFIED' })], name, away);
  assert.equal(s.shown.length, 0);
  s.notifier.update([item('1')], name, away);
  assert.equal(s.shown.length, 1);
});

test('an item that is opened again is announced again', () => {
  const s = setup();
  s.notifier.update([item('1')], name, away);
  s.notifier.update([item('1', { state: 'RESOLVED' })], name, away);
  s.notifier.update([item('1')], name, away);
  assert.equal(s.shown.length, 2);
});

test('a check that cannot be made keeps the notification and does not repeat it', () => {
  const s = setup();
  s.notifier.update([item('1')], name, away);
  s.notifier.update([item('1', { state: 'UNVERIFIED' })], name, away);
  assert.equal(s.shown[0].closed, false);
  s.notifier.update([item('1')], name, away);
  assert.equal(s.shown.length, 1);
});

test('what another tab announced is not announced again', () => {
  let stored: string[] = [];
  const shown: string[] = [];
  const deps = {
    load: () => stored,
    save: (ids: string[]) => { stored = ids; },
    show: (_t: string, _b: string, tag: string) => { shown.push(tag); return { close: () => {} }; },
    beep: () => {},
    open: () => {},
  };
  const one = new AttentionNotifier(deps);
  const two = new AttentionNotifier(deps);
  one.update([item('1')], name, away);
  two.update([item('1')], name, away);
  assert.deepEqual(shown, ['1']);
});

test('leaving the page takes its notifications with it', () => {
  const s = setup();
  s.notifier.update([item('1'), item('2')], name, away);
  s.notifier.closeAll();
  assert.deepEqual(s.shown.map((n) => n.closed), [true, true]);
});
