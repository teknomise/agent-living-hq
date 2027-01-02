// E05 batch 5.3: what the terminal viewer knows of one attempt, from the records of batch 5.2.
// Pure: no React, no xterm. Only the text of `output` records is ever written to the terminal;
// commands, tools and gaps are kept beside it.

export type RunState = 'live' | 'complete' | 'incomplete' | 'unknown';

export interface TerminalRecord {
  seq: number;
  at_ms: number;
  kind: string;
  shell_id?: string;
  call_id?: string;
  command?: string;
  text?: string;
  source?: string;
  status?: string;
  exit?: number | null;
  tool?: string;
  reason?: string;
  complete?: boolean;
}

/** One answer of `GET .../terminal` or one frame of `/ws/terminal`. */
export interface TerminalPage {
  session_id: string;
  attempt_id: string;
  available: boolean;
  /** null | NOT_STARTED | NOT_RETAINED | EXECUTOR_UNAVAILABLE */
  reason: string | null;
  state: RunState;
  records: TerminalRecord[];
  first_seq: number;
  last_seq: number;
  next_after: number;
  has_more: boolean;
  truncated: boolean;
}

export interface CommandEntry {
  /** Stable within the attempt: the seq of the record that told of it. */
  seq: number;
  command: string;
  shellId: string;
  startedMs: number;
  endedMs: number | null;
  status: 'running' | 'exited' | 'timeout' | 'killed' | 'unknown';
  exit: number | null;
}

export interface Feed {
  /** The last record taken; the cursor to continue from. */
  after: number;
  /** null until the server has answered once. */
  state: RunState | null;
  available: boolean;
  reason: string | null;
  truncated: boolean;
  /** The whole of a finished attempt has been read. */
  final: boolean;
  hasOutput: boolean;
  commands: CommandEntry[];
  gaps: { seq: number; reason: string }[];
  tools: string[];
  /** Shell calls whose command has not started yet, and how many ended without ever starting. */
  waitingCalls: string[];
  refused: number;
}

export type Op =
  | { type: 'write'; text: string }
  /** What follows belongs to this command. */
  | { type: 'command'; seq: number }
  | { type: 'gap'; seq: number };

export function emptyFeed(): Feed {
  return { after: 0, state: null, available: false, reason: null, truncated: false, final: false, hasOutput: false, commands: [], gaps: [], tools: [], waitingCalls: [], refused: 0 };
}

const STATES: RunState[] = ['live', 'complete', 'incomplete', 'unknown'];

/** The page, if it is one of exactly this attempt; anything else is not shown. */
export function validPage(value: unknown, sessionId: string, attemptId: string): TerminalPage | null {
  const p = value as Partial<TerminalPage> | null;
  if (!p || typeof p !== 'object' || p.session_id !== sessionId || p.attempt_id !== attemptId) return null;
  if (!Array.isArray(p.records) || !STATES.includes(p.state as RunState) || typeof p.next_after !== 'number') return null;
  return p as TerminalPage;
}

const ENDS = ['exited', 'timeout', 'killed', 'unknown'];

export function applyPage(feed: Feed, page: TerminalPage): { feed: Feed; ops: Op[] } {
  const ops: Op[] = [];
  let { after, hasOutput, refused } = feed;
  let waitingCalls = feed.waitingCalls;
  const commands = feed.commands.slice();
  const gaps = feed.gaps.slice();
  const tools = feed.tools.slice();
  for (const r of page.records) {
    if (!r || typeof r.seq !== 'number' || r.seq <= after) continue;
    // The numbers run on without holes: one that is skipped was dropped before it could be read.
    if (after > 0 && r.seq > after + 1) {
      gaps.push({ seq: r.seq, reason: 'records_lost' });
      ops.push({ type: 'gap', seq: r.seq });
    }
    after = r.seq;
    if (r.kind === 'output' && typeof r.text === 'string') {
      if (r.text) {
        ops.push({ type: 'write', text: r.text });
        hasOutput = true;
      }
    } else if (r.kind === 'shell_start') {
      waitingCalls = waitingCalls.filter((c) => c !== r.call_id);
      commands.push({ seq: r.seq, command: String(r.command ?? ''), shellId: String(r.shell_id ?? ''), startedMs: r.at_ms, endedMs: null, status: 'running', exit: null });
      ops.push({ type: 'command', seq: r.seq });
    } else if (r.kind === 'shell_end') {
      let at = commands.length - 1;
      while (at >= 0 && !(commands[at].shellId === String(r.shell_id ?? '') && commands[at].status === 'running')) at -= 1;
      if (at >= 0) {
        const status = ENDS.includes(r.status ?? '') ? (r.status as CommandEntry['status']) : 'unknown';
        commands[at] = { ...commands[at], status, exit: typeof r.exit === 'number' ? r.exit : null, endedMs: r.at_ms };
      }
    } else if (r.kind === 'gap') {
      gaps.push({ seq: r.seq, reason: String(r.reason ?? '') });
      ops.push({ type: 'gap', seq: r.seq });
    } else if (r.kind === 'tool' && r.tool) {
      if (!tools.includes(r.tool)) tools.push(r.tool);
      if ((r.tool === 'bash' || r.tool === 'shell') && r.call_id) waitingCalls = [...waitingCalls, r.call_id];
    } else if (r.kind === 'tool_end' && r.status === 'failed' && r.call_id && waitingCalls.includes(r.call_id)) {
      waitingCalls = waitingCalls.filter((c) => c !== r.call_id);
      refused += 1;
    }
  }
  const over = (page.state === 'complete' || page.state === 'incomplete') && !page.has_more;
  return {
    ops,
    feed: {
      after: Math.max(after, page.next_after),
      // What was read to its end stays so, whatever a late or later answer says.
      state: feed.final ? feed.state : page.state,
      // A runtime that cannot be asked takes back nothing it has said.
      available: feed.final ? feed.available : page.available || (page.state === 'unknown' && feed.available),
      reason: feed.final ? feed.reason : page.reason,
      final: feed.final || over,
      truncated: feed.truncated || page.truncated,
      hasOutput,
      commands: over ? commands.map((c) => (c.status === 'running' ? { ...c, status: 'unknown' as const } : c)) : commands,
      gaps,
      tools,
      waitingCalls,
      refused,
    },
  };
}

/** Nothing more will come. */
export function isFinal(page: TerminalPage): boolean {
  return !page.has_more && (page.state === 'complete' || page.state === 'incomplete');
}

/** How the page stands with the server. */
export type Link = 'loading' | 'open' | 'reconnecting' | 'offline' | 'denied';

export type StatusCode =
  | 'loading' | 'waiting' | 'receiving' | 'reconnecting' | 'offline' | 'complete' | 'incomplete'
  | 'truncated' | 'unavailable' | 'denied' | 'unknown';

export interface TerminalStatus {
  code: StatusCode;
  label: string;
  tone: 'live' | 'quiet' | 'warn' | 'bad';
}

const STATUS: Record<StatusCode, [string, TerminalStatus['tone']]> = {
  loading: ['Memuat keluaran…', 'quiet'],
  waiting: ['Menunggu aktivitas shell', 'quiet'],
  receiving: ['Menerima keluaran langsung', 'live'],
  reconnecting: ['Menghubungkan kembali…', 'warn'],
  offline: ['Terputus', 'bad'],
  complete: ['Eksekusi berakhir', 'quiet'],
  incomplete: ['Keluaran tidak lengkap', 'warn'],
  truncated: ['Riwayat terpotong', 'warn'],
  unavailable: ['Keluaran tidak tersedia', 'warn'],
  denied: ['Akses ditolak', 'bad'],
  unknown: ['Status belum diketahui', 'warn'],
};

/** A command that ended badly: a non-zero exit, stopped, or out of time. */
export const commandFailed = (c: CommandEntry): boolean =>
  c.status === 'killed' || c.status === 'timeout' || (c.status === 'exited' && c.exit !== null && c.exit !== 0);

function statusCode(feed: Feed, link: Link): StatusCode {
  if (link === 'denied' || link === 'offline' || link === 'reconnecting') return link;
  if (link === 'loading' || feed.state === null) return 'loading';
  if (feed.state === 'unknown') return 'unknown';
  if (!feed.available && (feed.reason === 'NOT_RETAINED' || feed.state !== 'live')) return 'unavailable';
  if (feed.state === 'live') return feed.commands.some((c) => c.status === 'running') ? 'receiving' : 'waiting';
  if (feed.gaps.length > 0 || feed.state === 'incomplete') return 'incomplete';
  return feed.truncated ? 'truncated' : 'complete';
}

export function terminalStatus(feed: Feed, link: Link): TerminalStatus {
  const code = statusCode(feed, link);
  const [label, tone] = STATUS[code];
  if (code !== 'complete' && code !== 'incomplete' && code !== 'truncated') return { code, label, tone };
  // How the commands ended is said beside how the execution ended: one is not the other.
  const failed = feed.commands.filter(commandFailed).length;
  if (failed) return { code, label: `${label} · ${failed} perintah gagal`, tone: 'warn' };
  if (code === 'complete' && feed.refused) return { code, label: `${label} · ${feed.refused} perintah tidak dijalankan`, tone: 'warn' };
  if (code !== 'complete' || !feed.commands.length) return { code, label, tone };
  const untold = feed.commands.filter((c) => c.status !== 'exited' || c.exit === null).length;
  if (untold) return { code, label: `${label} · hasil ${untold} perintah tidak diketahui`, tone: 'warn' };
  return { code, label: `${label} · Semua perintah berhasil`, tone };
}

/** Why something is missing, in words. */
export const GAP_LABEL: Record<string, string> = {
  records_lost: 'Sebagian keluaran di tengah sudah dibuang server sebelum sempat dibaca.',
  output_too_large: 'Keluaran terlalu besar; sebagian tidak disimpan.',
  output_unreadable: 'Keluaran tidak bisa dibaca dari runtime.',
  output_gone: 'Keluaran sudah tidak ada di runtime.',
  output_incomplete: 'Runtime tidak memberi keluaran lengkap.',
  binary_output: 'Keluaran biner tidak ditampilkan.',
  event_stream_lost: 'Aliran kejadian runtime terputus; sebagian bisa terlewat.',
  ended_while_running: 'Eksekusi berakhir saat perintah masih berjalan.',
  runtime_unavailable: 'Runtime tidak bisa dihubungi.',
};

export const toolNames = (feed: Feed): string[] => feed.tools;

/** A command or a test of this session is running, as far as the runtime's events show. */
export function shellBusy(s: { status: string; activity?: { kind: string; since_ms: number; ended_ms: number | null } | null }): boolean {
  const a = s.activity;
  return s.status === 'running' && Boolean(a && a.ended_ms === null && (a.kind === 'command' || a.kind === 'test'));
}

export const FONT = { min: 10, max: 22, standard: 13 };

/** One step larger or smaller; 0 = back to the standard size. */
export function nextFontSize(size: number, step: -1 | 0 | 1): number {
  return step === 0 ? FONT.standard : Math.min(FONT.max, Math.max(FONT.min, size + step));
}

/** How one account likes the viewer. Never anything of what a terminal said. */
export interface TerminalPrefs {
  font: number;
  sidebar: boolean;
}

const prefsKey = (principal: string) => `ahq.terminal.v1.${principal}`;

export function loadTerminalPrefs(store: Pick<Storage, 'getItem'>, principal: string): TerminalPrefs {
  const standard = { font: FONT.standard, sidebar: true };
  try {
    const kept = JSON.parse(store.getItem(prefsKey(principal)) ?? 'null') as Partial<TerminalPrefs> | null;
    return {
      font: typeof kept?.font === 'number' && kept.font >= FONT.min && kept.font <= FONT.max ? kept.font : standard.font,
      sidebar: typeof kept?.sidebar === 'boolean' ? kept.sidebar : standard.sidebar,
    };
  } catch {
    return standard;
  }
}

export function saveTerminalPrefs(store: Pick<Storage, 'setItem'>, principal: string, prefs: TerminalPrefs): void {
  try {
    store.setItem(prefsKey(principal), JSON.stringify({ font: prefs.font, sidebar: prefs.sidebar }));
  } catch {
    /* storage unavailable: the standard look */
  }
}

/** An attempt that stays on screen, and the latest one there was when it was settled on. */
export interface AttemptPick {
  attempt: string;
  newest: string;
}

/**
 * A new attempt has started. Without a pick the latest is followed, except while the reader is back
 * in the one on screen (scrolled up, searching, selecting): then that one stays.
 */
export function followAttempt(shown: string | undefined, latest: string, pick: AttemptPick | undefined, reading: boolean): AttemptPick | undefined {
  if (pick) return pick;
  return shown && shown !== latest && reading ? { attempt: shown, newest: shown } : undefined;
}

/** An attempt that began after the one on screen was settled on. */
export const newerAttempt = (pick: AttemptPick | undefined, latest: string): boolean => Boolean(pick && pick.newest !== latest);

/** Where the reading of an attempt stood, in this page only. Never any of its words. */
export interface ReadingPlace {
  following: boolean;
  line: number;
}

const places = new Map<string, ReadingPlace>();
let era = 0;

/** Taken when a view opens: what it kept for an account that has gone since is not written. */
export const readingEra = (): number => era;

export const readingPlace = (attempt: string): ReadingPlace | undefined => places.get(attempt);
export function keepReadingPlace(attempt: string, place: ReadingPlace, openedIn: number): void {
  if (openedIn === era) places.set(attempt, place);
}
/** With the view of an account goes where it was reading. */
export function forgetReadingPlaces(): void {
  era += 1;
  places.clear();
}

/** Whether the text leaves the cursor at the start of a line; null = it moved nothing. */
export function endsLine(text: string): boolean | null {
  // eslint-disable-next-line no-control-regex
  const seen = text.replace(/\u001b\[[0-9;:]*m/g, '');
  return seen === '' ? null : seen.endsWith('\n') || seen.endsWith('\r');
}

/** The text of a terminal buffer, wrapped rows joined again, without the empty end. */
export function bufferText(rows: { text: string; wrapped: boolean }[]): string {
  const lines: string[] = [];
  for (const row of rows) {
    if (row.wrapped && lines.length) lines[lines.length - 1] += row.text;
    else lines.push(row.text);
  }
  while (lines.length && !lines[lines.length - 1].trim()) lines.pop();
  return lines.join('\n');
}
