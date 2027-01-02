import assert from 'node:assert/strict';
import test from 'node:test';
import {
  applyPage, bufferText, emptyFeed, endsLine, forgetReadingPlaces, isFinal, keepReadingPlace, readingEra, readingPlace, loadTerminalPrefs, nextFontSize, saveTerminalPrefs, shellBusy,
  followAttempt, newerAttempt, terminalStatus, toolNames, validPage, type TerminalPage, type TerminalRecord,
} from '../src/lib/terminal';

const page = (records: TerminalRecord[] = [], over: Partial<TerminalPage> = {}): TerminalPage => ({
  session_id: 's1',
  attempt_id: 'a1',
  available: true,
  reason: null,
  state: 'live',
  records,
  first_seq: records.length ? records[0].seq : 0,
  last_seq: records.length ? records[records.length - 1].seq : 0,
  next_after: records.length ? records[records.length - 1].seq : 0,
  has_more: false,
  truncated: false,
  ...over,
});
const rec = (seq: number, kind: string, more: Record<string, unknown> = {}): TerminalRecord => ({ seq, at_ms: 1_000 + seq, kind, ...more });
const start = (seq: number, id: string, command: string) => rec(seq, 'shell_start', { shell_id: id, call_id: `c-${id}`, command });
const out = (seq: number, text: string, id = 'x') => rec(seq, 'output', { shell_id: id, call_id: `c-${id}`, text });
const written = (ops: { type: string; text?: string }[]) => ops.filter((o) => o.type === 'write').map((o) => o.text).join('');

test('only output records are written to the terminal, in order', () => {
  const { feed, ops } = applyPage(emptyFeed(), page([
    rec(1, 'tool', { call_id: 'c-x', tool: 'shell' }),
    start(2, 'x', 'npm run build'),
    out(3, 'one\n'),
    out(4, 'two\n'),
    rec(5, 'shell_end', { shell_id: 'x', call_id: 'c-x', status: 'exited', exit: 0 }),
    rec(6, 'tool_end', { call_id: 'c-x', status: 'success', exit: 0, truncated: false }),
  ]));
  assert.equal(written(ops), 'one\ntwo\n');
  assert.equal(feed.after, 6);
  assert.deepEqual(feed.commands.map((c) => [c.command, c.status, c.exit]), [['npm run build', 'exited', 0]]);
});

test('records already seen are not written again', () => {
  const first = applyPage(emptyFeed(), page([out(1, 'a\n'), out(2, 'b\n')]));
  const second = applyPage(first.feed, page([out(2, 'b\n'), out(3, 'c\n')]));
  assert.equal(written(second.ops), 'c\n');
  const third = applyPage(second.feed, page([out(1, 'a\n')], { next_after: 1 }));
  assert.equal(third.ops.length, 0);
  assert.equal(third.feed.after, 3);
});

test('a new command starts on its own line with colours reset, and no prompt is made up', () => {
  const { ops } = applyPage(emptyFeed(), page([start(1, 'x', 'a'), out(2, '\u001b[31mred'), start(3, 'y', 'b'), out(4, 'next', 'y')]));
  assert.deepEqual(ops.map((o) => o.type), ['command', 'write', 'command', 'write']);
  assert.equal(written(ops), '\u001b[31mrednext');
});

test('output without its command start is still shown', () => {
  const { ops, feed } = applyPage(emptyFeed(), page([out(7, 'left\n')], { truncated: true, first_seq: 7 }));
  assert.equal(written(ops), 'left\n');
  assert.equal(feed.truncated, true);
});

test('a gap is kept as information and never written as output', () => {
  const { feed, ops } = applyPage(emptyFeed(), page([out(1, 'a\n'), rec(2, 'gap', { reason: 'output_too_large', shell_id: 'x' })]));
  assert.equal(written(ops), 'a\n');
  assert.deepEqual(feed.gaps, [{ seq: 2, reason: 'output_too_large' }]);
});

test('a command without an end is not shown as running once the attempt is over', () => {
  const live = applyPage(emptyFeed(), page([start(1, 'x', 'sleep 9')]));
  assert.equal(live.feed.commands[0].status, 'running');
  const over = applyPage(live.feed, page([], { state: 'incomplete', next_after: 1 }));
  assert.equal(over.feed.commands[0].status, 'unknown');
});

test('status says complete only when nothing is missing', () => {
  const done = applyPage(emptyFeed(), page([out(1, 'a\n'), rec(2, 'end', { complete: true })], { state: 'complete' })).feed;
  assert.equal(terminalStatus(done, 'open').code, 'complete');
  assert.equal(terminalStatus(done, 'open').label, 'Eksekusi berakhir');
  const gap = applyPage(emptyFeed(), page([out(1, 'a\n'), rec(2, 'gap', { reason: 'output_gone' })], { state: 'complete' })).feed;
  assert.equal(terminalStatus(gap, 'open').code, 'incomplete');
  const cut = applyPage(emptyFeed(), page([out(5, 'a\n')], { state: 'complete', truncated: true, first_seq: 5 })).feed;
  assert.equal(terminalStatus(cut, 'open').code, 'truncated');
});

test('status covers waiting, receiving, reconnecting, offline, denied, unavailable and unknown', () => {
  const waiting = applyPage(emptyFeed(), page([], {})).feed;
  assert.equal(terminalStatus(waiting, 'open').code, 'waiting');
  const running = applyPage(emptyFeed(), page([start(1, 'x', 'a')])).feed;
  assert.equal(terminalStatus(running, 'open').code, 'receiving');
  assert.equal(terminalStatus(running, 'reconnecting').code, 'reconnecting');
  assert.equal(terminalStatus(running, 'offline').code, 'offline');
  assert.equal(terminalStatus(running, 'denied').code, 'denied');
  assert.equal(terminalStatus(emptyFeed(), 'loading').code, 'loading');
  const gone = applyPage(emptyFeed(), page([], { available: false, reason: 'NOT_RETAINED', state: 'incomplete' })).feed;
  assert.equal(terminalStatus(gone, 'open').code, 'unavailable');
  const away = applyPage(running, page([], { available: false, reason: 'EXECUTOR_UNAVAILABLE', state: 'unknown', next_after: 1 })).feed;
  assert.equal(terminalStatus(away, 'open').code, 'unknown');
});

test('a page without an answer from the runtime keeps what is already known', () => {
  const first = applyPage(emptyFeed(), page([start(1, 'x', 'a'), out(2, 'a\n')])).feed;
  const away = applyPage(first, page([], { available: false, reason: 'EXECUTOR_UNAVAILABLE', state: 'unknown', next_after: 2 })).feed;
  assert.equal(away.after, 2);
  assert.equal(away.commands.length, 1);
  assert.equal(away.hasOutput, true);
});

test('only a finished page with nothing more ends the reading', () => {
  assert.equal(isFinal(page([], { state: 'complete' })), true);
  assert.equal(isFinal(page([], { state: 'incomplete' })), true);
  assert.equal(isFinal(page([], { state: 'complete', has_more: true })), false);
  assert.equal(isFinal(page([], { state: 'unknown' })), false);
  assert.equal(isFinal(page([], {})), false);
});

test('a frame of another session or attempt, or a malformed one, is refused', () => {
  assert.ok(validPage({ ...page(), kind: 'terminal' }, 's1', 'a1'));
  assert.equal(validPage(page(), 's2', 'a1'), null);
  assert.equal(validPage(page(), 's1', 'a2'), null);
  assert.equal(validPage({ session_id: 's1', attempt_id: 'a1' }, 's1', 'a1'), null);
  assert.equal(validPage(null, 's1', 'a1'), null);
});

test('the tools of a run without shell are named once each', () => {
  const { feed } = applyPage(emptyFeed(), page([
    rec(1, 'tool', { call_id: '1', tool: 'read' }),
    rec(2, 'tool', { call_id: '2', tool: 'edit' }),
    rec(3, 'tool', { call_id: '3', tool: 'read' }),
  ]));
  assert.deepEqual(toolNames(feed), ['read', 'edit']);
});

test('shell activity of a session is what the runtime shows now', () => {
  assert.equal(shellBusy({ status: 'running', activity: { kind: 'command', since_ms: 1, ended_ms: null } }), true);
  assert.equal(shellBusy({ status: 'running', activity: { kind: 'test', since_ms: 1, ended_ms: null } }), true);
  assert.equal(shellBusy({ status: 'running', activity: { kind: 'reading', since_ms: 1, ended_ms: null } }), false);
  assert.equal(shellBusy({ status: 'running', activity: { kind: 'command', since_ms: 1, ended_ms: 2 } }), false);
  assert.equal(shellBusy({ status: 'completed', activity: { kind: 'command', since_ms: 1, ended_ms: null } }), false);
});

test('font size stays within its limits and reset returns the standard one', () => {
  assert.equal(nextFontSize(13, 1), 14);
  assert.equal(nextFontSize(22, 1), 22);
  assert.equal(nextFontSize(10, -1), 10);
  assert.equal(nextFontSize(18, 0), 13);
});

test('preferences are kept per account and hold no terminal content', () => {
  const store = new Map<string, string>();
  const like = { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) };
  saveTerminalPrefs(like, 'ana', { font: 17, sidebar: false });
  assert.deepEqual(loadTerminalPrefs(like, 'ana'), { font: 17, sidebar: false });
  assert.deepEqual(loadTerminalPrefs(like, 'budi'), { font: 13, sidebar: true });
  store.set('ahq.terminal.v1.budi', '{"font":400,"sidebar":"x"}');
  assert.deepEqual(loadTerminalPrefs(like, 'budi'), { font: 13, sidebar: true });
  store.set('ahq.terminal.v1.budi', 'not json');
  assert.deepEqual(loadTerminalPrefs(like, 'budi'), { font: 13, sidebar: true });
});

test('a reading place is kept per attempt and dropped with the account', () => {
  keepReadingPlace('s1/a1', { following: false, line: 40 }, readingEra());
  keepReadingPlace('s1/a2', { following: true, line: 0 }, readingEra());
  assert.deepEqual(readingPlace('s1/a1'), { following: false, line: 40 });
  assert.equal(readingPlace('s1/a2')?.following, true);
  forgetReadingPlaces();
  assert.equal(readingPlace('s1/a1'), undefined);
});

test('the end of a line is seen through colour codes', () => {
  assert.equal(endsLine('a\n'), true);
  assert.equal(endsLine('a\n\u001b[0m'), true);
  assert.equal(endsLine('\u001b[31ma'), false);
  assert.equal(endsLine('\u001b[0m'), null);
});

test('wrapped rows become one line again and the empty end is left out', () => {
  assert.equal(
    bufferText([{ text: 'abc', wrapped: false }, { text: 'def', wrapped: true }, { text: 'g', wrapped: false }, { text: '', wrapped: false }]),
    'abcdef\ng',
  );
});

test('a late answer does not take a finished attempt back', () => {
  const done = applyPage(emptyFeed(), page([out(1, 'a\n')], { state: 'complete' })).feed;
  for (const over of [{ state: 'live' as const }, { state: 'unknown' as const, available: false, reason: 'EXECUTOR_UNAVAILABLE' }, { state: 'incomplete' as const, available: false, reason: 'NOT_RETAINED' }]) {
    const late = applyPage(done, page([], { ...over, next_after: 1 })).feed;
    assert.equal(terminalStatus(late, 'open').code, 'complete', over.state);
  }
});

test('records dropped in the middle are said, not joined silently', () => {
  const first = applyPage(emptyFeed(), page([out(1, 'a\n'), out(2, 'b\n')])).feed;
  const { feed, ops } = applyPage(first, page([out(9, 'z\n')], { truncated: true, first_seq: 9 }));
  assert.deepEqual(feed.gaps, [{ seq: 9, reason: 'records_lost' }]);
  assert.deepEqual(ops.map((o) => o.type), ['gap', 'write']);
  // The first read of an attempt that lost its oldest records is only truncated.
  assert.deepEqual(applyPage(emptyFeed(), page([out(9, 'z\n')], { truncated: true, first_seq: 9 })).feed.gaps, []);
});

test('a view that was open when the account went writes no place afterwards', () => {
  const era = readingEra();
  forgetReadingPlaces();
  keepReadingPlace('s9/a9', { following: false, line: 3 }, era);
  assert.equal(readingPlace('s9/a9'), undefined);
  keepReadingPlace('s9/a9', { following: false, line: 3 }, readingEra());
  assert.equal(readingPlace('s9/a9')?.line, 3);
});

// Batch 5.4: how the execution ended and how its commands ended are two facts.
const end = (seq: number, id: string, status: string, exit?: number) => rec(seq, 'shell_end', { shell_id: id, status, exit });
const ran = (ends: [string, number?][], over: Partial<TerminalPage> = {}) =>
  applyPage(emptyFeed(), page(ends.flatMap(([status, exit], n) => [
    start(2 * n + 1, `s${n}`, 'x'), end(2 * n + 2, `s${n}`, status, exit),
  ]), { state: 'complete', ...over })).feed;

test('an execution that ended says how its commands ended, without calling itself failed', () => {
  assert.deepEqual(terminalStatus(ran([['exited', 0], ['exited', 0]]), 'open'), {
    code: 'complete', label: 'Eksekusi berakhir · Semua perintah berhasil', tone: 'quiet',
  });
  assert.deepEqual(terminalStatus(ran([['exited', 1], ['exited', 0]]), 'open'), {
    code: 'complete', label: 'Eksekusi berakhir · 1 perintah gagal', tone: 'warn',
  });
  assert.equal(terminalStatus(ran([['exited', 2], ['killed'], ['timeout']]), 'open').label, 'Eksekusi berakhir · 3 perintah gagal');
  // A result nobody knows is neither a success nor a failure.
  assert.equal(terminalStatus(ran([['exited', 0], ['unknown']]), 'open').label, 'Eksekusi berakhir · hasil 1 perintah tidak diketahui');
  // What is gone may have held a failure: success of all is not claimed.
  assert.equal(terminalStatus(ran([['exited', 0]], { truncated: true }), 'open').label, 'Riwayat terpotong');
  assert.equal(terminalStatus(ran([['exited', 1]], { truncated: true }), 'open').label, 'Riwayat terpotong · 1 perintah gagal');
  assert.equal(terminalStatus(ran([['exited', 1]], { state: 'incomplete' }), 'open').label, 'Keluaran tidak lengkap · 1 perintah gagal');
});

test('a new attempt is followed, unless the reader is in the middle of the old one', () => {
  // At the end of the latest: follow.
  assert.equal(followAttempt('a1', 'a2', undefined, false), undefined);
  // Reading back or searching: stay, and know that there is a newer one.
  const held = followAttempt('a1', 'a2', undefined, true)!;
  assert.deepEqual(held, { attempt: 'a1', newest: 'a1' });
  assert.equal(newerAttempt(held, 'a2'), true);
  // An attempt chosen by hand stays; only one that started after the choice is announced.
  const chosen = { attempt: 'a1', newest: 'a2' };
  assert.equal(followAttempt('a2', 'a3', chosen, false), chosen);
  assert.equal(newerAttempt(chosen, 'a2'), false);
  assert.equal(newerAttempt(chosen, 'a3'), true);
  assert.equal(newerAttempt(undefined, 'a3'), false);
  // Nothing was shown yet, or nothing changed.
  assert.equal(followAttempt(undefined, 'a2', undefined, true), undefined);
  assert.equal(followAttempt('a2', 'a2', undefined, true), undefined);
});

test('a shell command that was refused before it ran is not counted as a success', () => {
  const feed = applyPage(emptyFeed(), page([
    rec(1, 'tool', { call_id: 'c-s0', tool: 'bash' }), start(2, 's0', 'x'), end(3, 's0', 'exited', 0),
    rec(4, 'tool_end', { call_id: 'c-s0', status: 'success' }),
    rec(5, 'tool', { call_id: 'c-no', tool: 'bash' }), rec(6, 'tool_end', { call_id: 'c-no', status: 'failed' }),
    rec(7, 'tool', { call_id: 'c-rd', tool: 'read' }), rec(8, 'tool_end', { call_id: 'c-rd', status: 'failed' }),
  ], { state: 'complete' })).feed;
  assert.equal(terminalStatus(feed, 'open').label, 'Eksekusi berakhir · 1 perintah tidak dijalankan');
});
