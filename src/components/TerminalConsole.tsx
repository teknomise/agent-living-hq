// E05 batch 5.3: the terminal of one attempt, read only. Keys and paste reach no process: xterm has
// its input switched off, nothing listens for what it would send, and the socket only receives.
// Output is written to xterm as the server cleaned it; commands, tools and gaps stand beside it.

import { useEffect, useRef, useState } from 'react';
import { Terminal, type IMarker } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { SearchAddon } from '@xterm/addon-search';
import '@xterm/xterm/css/xterm.css';
import {
  ArrowDownToLine, ChevronDown, ChevronUp, Copy, History, Maximize2, Minimize2, PanelLeftClose,
  PanelLeftOpen, Search, ShieldAlert, Text, X, ZoomIn, ZoomOut,
} from 'lucide-react';
import {
  FONT, GAP_LABEL, bufferText, endsLine, keepReadingPlace, nextFontSize, readingEra, readingPlace, terminalStatus,
  toolNames, type CommandEntry, type Feed, type Op, type TerminalStatus,
} from '../lib/terminal';
import { useTerminalFeed, type TerminalSink } from '../lib/useTerminalFeed';

const SCROLLBACK = 5_000;

/** Readable on the near-black ground, the bright set included. */
const THEME = {
  background: '#05090F', foreground: '#D5DFE5', cursor: '#05090F', cursorAccent: '#05090F',
  selectionBackground: '#3B5C7A', selectionInactiveBackground: '#2B4156',
  black: '#5B6B7A', red: '#F87171', green: '#34D399', yellow: '#FBBF24', blue: '#60A5FA', magenta: '#C084FC', cyan: '#38BDF8', white: '#D5DFE5',
  brightBlack: '#8293A3', brightRed: '#FCA5A5', brightGreen: '#6EE7B7', brightYellow: '#FDE68A', brightBlue: '#93C5FD', brightMagenta: '#D8B4FE', brightCyan: '#7DD3FC', brightWhite: '#FFFFFF',
};
const MATCHES = { matchBackground: '#5C4A12', activeMatchBackground: '#A8780A', matchOverviewRuler: '#D8B56B', activeMatchColorOverviewRuler: '#FFC83D' };

const TOOL_BUTTON =
  'h-7 min-w-7 px-1.5 inline-flex items-center justify-center gap-1 rounded-md text-hq-platinum hover:bg-hq-steel disabled:opacity-35 disabled:cursor-not-allowed disabled:hover:bg-transparent cursor-pointer shrink-0';

const TONE: Record<TerminalStatus['tone'], string> = {
  live: 'border-hq-green/60 text-hq-green',
  quiet: 'border-hq-gunmetal text-hq-platinum',
  warn: 'border-amber-500/60 text-amber-200',
  bad: 'border-hq-red/60 text-hq-red',
};

const COMMAND_STATE: Record<CommandEntry['status'], string> = {
  running: 'berjalan', exited: 'selesai', timeout: 'kehabisan waktu', killed: 'dihentikan', unknown: 'hasil tidak diketahui',
};

const commandResult = (c: CommandEntry) =>
  c.status === 'exited' && c.exit !== null ? (c.exit === 0 ? 'berhasil (exit 0)' : `Perintah gagal (exit ${c.exit})`) : COMMAND_STATE[c.status];

function emptyText(feed: Feed, status: TerminalStatus): string {
  if (status.code === 'denied') return 'Anda tidak lagi boleh membaca keluaran ini. Isinya sudah dihapus dari layar.';
  if (status.code === 'loading') return 'Memuat keluaran…';
  if (status.code === 'unavailable') return 'Keluaran attempt ini tidak disimpan lagi oleh server.';
  if (feed.reason === 'NOT_STARTED') return 'Menunggu eksekusi dimulai.';
  if (status.code === 'unknown') return 'Runtime tidak bisa ditanya sekarang. Keluaran belum diketahui.';
  if (feed.commands.length) return 'Perintah belum mengeluarkan teks.';
  if (feed.state === 'live') return 'Menunggu aktivitas shell. Keluaran muncul saat agen menjalankan perintah.';
  const tools = toolNames(feed);
  return tools.length
    ? `Agen tidak menjalankan perintah shell pada attempt ini. Alat yang dipakai: ${tools.join(', ')}.`
    : 'Tidak ada keluaran shell pada attempt ini.';
}

function copyText(text: string): Promise<void> {
  if (navigator.clipboard) return navigator.clipboard.writeText(text);
  // Without a secure context there is no clipboard API.
  const box = document.createElement('textarea');
  box.value = text;
  document.body.appendChild(box);
  box.select();
  const copied = document.execCommand('copy');
  box.remove();
  return copied ? Promise.resolve() : Promise.reject(new Error('copy'));
}

interface Props {
  sessionId: string;
  attemptId: string;
  font: number;
  onFont: (size: number) => void;
  sidebar: boolean;
  onToggleSidebar: () => void;
  maximized: boolean;
  onToggleMaximized: () => void;
  /** null = this is the first attempt. */
  onPreviousAttempt: (() => void) | null;
  /** Whether the reader is back in this output: scrolled up, searching or selecting. */
  onReading: (reading: boolean) => void;
  /** Grows when the server says that what this account may see has changed. */
  access: number;
}

export default function TerminalConsole({
  sessionId, attemptId, font, onFont, sidebar, onToggleSidebar, maximized, onToggleMaximized, onPreviousAttempt,
  onReading, access,
}: Props) {
  const host = useRef<HTMLDivElement>(null);
  const term = useRef<Terminal | null>(null);
  const search = useRef<SearchAddon | null>(null);
  const refit = useRef<() => void>(() => {});
  const fitAtOnce = useRef<() => void>(() => {});
  const marks = useRef(new Map<number, IMarker>());
  const atLineStart = useRef(true);
  /** The reading place has been taken up: only from then on is it the reader's own. */
  const placed = useRef(false);
  const [dropped, setDropped] = useState(false);
  const [atBottom, setAtBottom] = useState(true);
  const [unseen, setUnseen] = useState(false);
  const [selected, setSelected] = useState(false);
  const [finding, setFinding] = useState(false);
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<{ at: number; of: number } | null>(null);
  const [asText, setAsText] = useState<string | null>(null);
  const textOpen = useRef(false);
  textOpen.current = asText !== null;
  const textBox = useRef<HTMLPreElement>(null);
  const [listed, setListed] = useState(false);
  const [note, setNote] = useState('');
  const context = `${sessionId}/${attemptId}`;

  const readText = () => {
    const buffer = term.current?.buffer.active;
    if (!buffer) return '';
    const rows = [];
    for (let i = 0; i < buffer.length; i += 1) {
      const line = buffer.getLine(i);
      if (line) rows.push({ text: line.translateToString(true), wrapped: line.isWrapped });
    }
    return bufferText(rows);
  };

  /** Something of the text view is selected right now. */
  const selectingText = () => {
    const s = window.getSelection();
    return Boolean(s && !s.isCollapsed && textBox.current?.contains(s.anchorNode));
  };

  // Declared before the feed: the terminal exists when the first records arrive.
  useEffect(() => {
    const xterm = new Terminal({
      disableStdin: true,
      convertEol: true,
      cursorBlink: false,
      cursorInactiveStyle: 'none',
      scrollback: SCROLLBACK,
      fontFamily: "'JetBrains Mono', ui-monospace, SFMono-Regular, Menlo, Consolas, monospace",
      fontSize: font,
      lineHeight: 1.25,
      theme: THEME,
      // Needed for the search marks.
      allowProposedApi: true,
      // Nothing the output says opens a link or moves a window.
      linkHandler: { activate: () => {} },
      windowOptions: {},
    });
    // Titles (0, 1, 2), links (8) and the clipboard (52) are swallowed, whatever the server let by.
    for (const osc of [0, 1, 2, 8, 52]) xterm.parser.registerOscHandler(osc, () => true);
    // No keystroke is the terminal's: Tab leaves it, Ctrl+C copies, scrolling is handled around it.
    xterm.attachCustomKeyEventHandler(() => false);
    const fit = new FitAddon();
    const finder = new SearchAddon();
    xterm.loadAddon(fit);
    xterm.loadAddon(finder);
    const box = host.current!;
    xterm.open(box);
    const input = xterm.textarea;
    if (input) {
      // A phone shows no on-screen keyboard for something that takes no input.
      input.readOnly = true;
      input.inputMode = 'none';
      input.setAttribute('aria-label', 'Keluaran terminal, hanya baca');
    }
    term.current = xterm;
    search.current = finder;
    atLineStart.current = true;
    const openedIn = readingEra();
    // The first line leaves the scrollback: from then on the oldest lines are not on this screen.
    xterm.registerMarker(0)?.onDispose(() => term.current === xterm && setDropped(true));

    const look = () => {
      const buffer = xterm.buffer.active;
      const bottom = buffer.viewportY >= buffer.baseY;
      setAtBottom(bottom);
      if (bottom) setUnseen(false);
    };
    const subscriptions = [
      xterm.onScroll(look),
      xterm.onRender(look),
      xterm.onSelectionChange(() => setSelected(xterm.hasSelection())),
      xterm.onWriteParsed(() => {
        // New lines replace the text, and with it a selection: they wait until it is let go.
        if (textOpen.current && !selectingText()) setAsText(readText());
      }),
      finder.onDidChangeResults((r) => setFound({ at: r.resultIndex + 1, of: r.resultCount })),
    ];

    let frame = 0;
    // A hidden or not yet laid out box has no size to fit into. This changes the view only.
    const fitBox = () => {
      if (box.clientWidth && box.clientHeight) fit.fit();
    };
    const fitNow = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(fitBox);
    };
    refit.current = fitNow;
    fitAtOnce.current = fitBox;
    const resize = new ResizeObserver(fitNow);
    resize.observe(box);
    // The measured cell depends on the font that has arrived.
    void document.fonts?.ready.then(() => {
      if (term.current !== xterm) return;
      const family = xterm.options.fontFamily!;
      xterm.options.fontFamily = 'monospace';
      xterm.options.fontFamily = family;
      fitNow();
    });

    return () => {
      // Gone already when access was refused.
      const live = term.current === xterm;
      if (live && placed.current) {
        const buffer = xterm.buffer.active;
        keepReadingPlace(context, { following: buffer.viewportY >= buffer.baseY, line: buffer.viewportY }, openedIn);
      }
      term.current = null;
      cancelAnimationFrame(frame);
      resize.disconnect();
      subscriptions.forEach((s) => s.dispose());
      marks.current.clear();
      if (live) xterm.dispose();
      search.current = null;
    };
    // The component is remounted for another attempt; font changes are applied below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!term.current) return;
    term.current.options.fontSize = font;
    refit.current();
  }, [font]);

  const sink: TerminalSink = {
    write(ops: Op[]) {
      const xterm = term.current;
      if (!xterm) return;
      let wrote = false;
      for (const op of ops) {
        if (op.type === 'write') {
          xterm.write(op.text);
          atLineStart.current = endsLine(op.text) ?? atLineStart.current;
          wrote = true;
          continue;
        }
        // The next command starts plain and on its own line; no prompt is made up for it.
        const before = op.type === 'command' ? `\u001b[0m${atLineStart.current ? '' : '\r\n'}` : '';
        if (op.type === 'command') atLineStart.current = true;
        xterm.write(before, () => {
          const marker = xterm.registerMarker(0);
          if (marker) marks.current.set(op.seq, marker);
        });
      }
      const buffer = xterm.buffer.active;
      if (wrote && buffer.viewportY < buffer.baseY) setUnseen(true);
    },
    clear() {
      marks.current.clear();
      // Disposed, not reset: a reset would still draw what waits to be parsed.
      const gone = term.current;
      term.current = null;
      search.current = null;
      gone?.dispose();
      setDropped(false);
      setAtBottom(true);
      setAsText(null);
      setFinding(false);
      setQuery('');
      setSelected(false);
      setListed(false);
      setUnseen(false);
    },
  };

  const { feed, link } = useTerminalFeed(sessionId, attemptId, sink, access);
  const reading = !atBottom || finding || asText !== null || selected;
  useEffect(() => {
    onReading(reading);
  }, [reading, onReading]);
  const status = terminalStatus(dropped ? { ...feed, truncated: true } : feed, link);
  const running = [...feed.commands].reverse().find((c) => c.status === 'running');
  const latest = running ?? feed.commands[feed.commands.length - 1];

  // Back to where this attempt was being read, once what is kept has been written.
  const restored = useRef(false);
  useEffect(() => {
    if (restored.current || link !== 'open') return;
    restored.current = true;
    const kept = readingPlace(context);
    const xterm = term.current;
    // After the lines are drawn: before that the scroll area is still empty and takes no position.
    if (kept && !kept.following && xterm) {
      // One frame each: the size (the command bar that has just appeared takes rows away), then the
      // scroll area that follows it, then the position. xterm moves from where that area stands.
      const steps = [() => fitAtOnce.current(), () => {}, () => xterm.scrollToLine(kept.line)];
      const next = () => {
        if (term.current !== xterm) return;
        steps.shift()?.();
        if (steps.length) requestAnimationFrame(next);
        else placed.current = true;
      };
      xterm.write('', () => requestAnimationFrame(next));
    } else xterm?.write('', () => (placed.current = true));
  }, [link, context]);

  const find = (back: boolean, wanted = query, incremental = false) => {
    if (!wanted) {
      search.current?.clearDecorations();
      setFound(null);
      return;
    }
    const options = { decorations: MATCHES, incremental };
    if (back) search.current?.findPrevious(wanted, options);
    else search.current?.findNext(wanted, options);
  };
  const closeFind = () => {
    setFinding(false);
    search.current?.clearDecorations();
    term.current?.clearSelection();
    setFound(null);
  };
  const openFind = () => {
    setAsText(null);
    setFinding(true);
  };

  const copy = () => {
    const picked = asText !== null ? String(window.getSelection() ?? '') : (term.current?.getSelection() ?? '');
    if (!picked) return setNote('Pilih teks dulu');
    void copyText(picked).then(() => setNote('Tersalin'), () => setNote('Gagal menyalin'));
  };
  useEffect(() => {
    if (!note) return;
    const timer = window.setTimeout(() => setNote(''), 1_800);
    return () => window.clearTimeout(timer);
  }, [note]);

  const plain = asText !== null;
  useEffect(() => {
    if (!plain) return;
    const changed = () => {
      const s = window.getSelection();
      setSelected(Boolean(s && !s.isCollapsed && textBox.current?.contains(s.anchorNode)));
    };
    let held = false;
    const follow = () => {
      changed();
      const now = selectingText();
      if (held && !now) setAsText(readText());
      held = now;
    };
    document.addEventListener('selectionchange', follow);
    changed();
    return () => {
      document.removeEventListener('selectionchange', follow);
      setSelected(term.current?.hasSelection() ?? false);
    };
  }, [plain]);
  // The text view opens where the reading was: at the end.
  useEffect(() => {
    if (plain && textBox.current) textBox.current.scrollTop = textBox.current.scrollHeight;
  }, [plain]);

  const toLatest = () => {
    term.current?.scrollToBottom();
    if (textBox.current) textBox.current.scrollTop = textBox.current.scrollHeight;
    setUnseen(false);
  };

  const onShortcut = (e: React.KeyboardEvent) => {
    const { key: pressed, ctrlKey, metaKey } = e;
    if ((ctrlKey || metaKey) && pressed.toLowerCase() === 'f') {
      e.preventDefault();
      openFind();
      return;
    }
    if (pressed === 'Escape' && finding) {
      // Handled here, so that it does not also end the enlarged view.
      e.preventDefault();
      e.stopPropagation();
      closeFind();
      return;
    }
    const xterm = term.current;
    // Only with the terminal itself focused: a button or the search box keeps its own.
    if (!xterm || e.target !== xterm.textarea) return;
    const moves: Record<string, () => void> = {
      PageUp: () => xterm.scrollPages(-1), PageDown: () => xterm.scrollPages(1),
      ArrowUp: () => xterm.scrollLines(-1), ArrowDown: () => xterm.scrollLines(1),
      Home: () => xterm.scrollToTop(), End: () => xterm.scrollToBottom(),
    };
    if (moves[pressed]) {
      e.preventDefault();
      moves[pressed]();
    }
  };

  const jump = (seq: number) => {
    const line = marks.current.get(seq)?.line;
    if (line === undefined || line < 0) return setNote('Bagian itu sudah di luar scrollback');
    setAsText(null);
    term.current?.scrollToLine(line);
  };

  // A finger scrolls the lines; xterm itself does not follow touch.
  const touch = useRef<{ y: number; rest: number } | null>(null);
  const onTouchStart = (e: React.TouchEvent) => {
    touch.current = { y: e.touches[0].clientY, rest: 0 };
  };
  const onTouchMove = (e: React.TouchEvent) => {
    const from = touch.current;
    const xterm = term.current;
    if (!from || !xterm || !host.current) return;
    const row = host.current.clientHeight / xterm.rows;
    const moved = from.rest + (from.y - e.touches[0].clientY) / row;
    const lines = Math.trunc(moved);
    if (lines) xterm.scrollLines(lines);
    touch.current = { y: e.touches[0].clientY, rest: moved - lines };
  };

  const gaps = [...new Set(feed.gaps.map((g) => g.reason))];

  return (
    <div data-terminal data-terminal-attempt={attemptId} className="flex-1 min-h-0 min-w-0 flex flex-col" onKeyDown={onShortcut}>
      <div className="shrink-0 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 px-2 py-1 border-b border-hq-gunmetal/55 bg-[#0B1622]">
        <span
          role="status"
          data-terminal-status={status.code}
          className={`inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-medium whitespace-nowrap ${TONE[status.tone]}`}
        >
          {status.code === 'receiving' && <span aria-hidden="true" className="w-1.5 h-1.5 rounded-full bg-hq-green motion-safe:animate-pulse" />}
          {status.label}
        </span>
        <span className="flex-1" />
        <div role="toolbar" aria-label="Alat terminal" className="flex items-center gap-0.5 max-w-full overflow-x-auto">
          <button type="button" className={`${TOOL_BUTTON} max-md:hidden`} onClick={onToggleSidebar} disabled={maximized} aria-pressed={sidebar} aria-label={sidebar ? 'Sembunyikan daftar sesi' : 'Tampilkan daftar sesi'} title={sidebar ? 'Sembunyikan daftar sesi' : 'Tampilkan daftar sesi'}>
            {sidebar ? <PanelLeftClose className="w-4 h-4" /> : <PanelLeftOpen className="w-4 h-4" />}
          </button>
          <button type="button" className={TOOL_BUTTON} onClick={onPreviousAttempt ?? undefined} disabled={!onPreviousAttempt} aria-label="Attempt sebelumnya" title="Attempt sebelumnya">
            <History className="w-4 h-4" />
          </button>
          <button type="button" className={TOOL_BUTTON} onClick={() => (finding ? closeFind() : openFind())} aria-expanded={finding} aria-label="Cari teks" title="Cari teks (Ctrl+F)">
            <Search className="w-4 h-4" />
          </button>
          <button type="button" className={TOOL_BUTTON} onClick={copy} disabled={!selected} aria-label="Salin teks terpilih" title={selected ? 'Salin teks terpilih (Ctrl+C)' : 'Pilih teks dulu, lalu salin'}>
            <Copy className="w-4 h-4" />
          </button>
          <button
            type="button"
            className={`${TOOL_BUTTON} ${plain ? 'bg-hq-steel' : ''}`}
            onClick={() => {
              if (plain) return setAsText(null);
              closeFind();
              setAsText(readText());
            }}
            aria-pressed={plain}
            aria-label="Tampilan teks biasa"
            title="Tampilan teks biasa: pilih dan salin seperti halaman web"
          >
            <Text className="w-4 h-4" />
          </button>
          <button type="button" className={TOOL_BUTTON} onClick={() => onFont(nextFontSize(font, -1))} disabled={font <= FONT.min} aria-label="Perkecil huruf" title="Perkecil huruf">
            <ZoomOut className="w-4 h-4" />
          </button>
          <button type="button" className={`${TOOL_BUTTON} text-[11px] font-mono tabular-nums`} onClick={() => onFont(nextFontSize(font, 0))} aria-label={`${font}px, kembalikan ukuran huruf standar`} title="Ukuran huruf standar">
            {font}px
          </button>
          <button type="button" className={TOOL_BUTTON} onClick={() => onFont(nextFontSize(font, 1))} disabled={font >= FONT.max} aria-label="Perbesar huruf" title="Perbesar huruf">
            <ZoomIn className="w-4 h-4" />
          </button>
          <button type="button" className={TOOL_BUTTON} onClick={toLatest} aria-label="Ke keluaran terbaru" title="Ke keluaran terbaru (End)">
            <ArrowDownToLine className="w-4 h-4" />
          </button>
          <button type="button" className={TOOL_BUTTON} onClick={onToggleMaximized} aria-pressed={maximized} aria-label={maximized ? 'Kembalikan ukuran terminal' : 'Perbesar terminal'} title={maximized ? 'Kembalikan ukuran terminal (Esc)' : 'Perbesar terminal'}>
            {maximized ? <Minimize2 className="w-4 h-4" /> : <Maximize2 className="w-4 h-4" />}
          </button>
        </div>
      </div>

      {finding && (
        <div role="search" className="shrink-0 flex items-center gap-1 px-2 py-1 border-b border-hq-gunmetal/55 bg-[#0B1622]">
          <input
            autoFocus
            type="text"
            value={query}
            onChange={({ target }) => {
              setQuery(target.value);
              find(false, target.value, true);
            }}
            onKeyDown={(e) => {
              const { key: pressed, shiftKey: back } = e;
              if (pressed === 'Enter') find(back);
            }}
            aria-label="Teks yang dicari"
            placeholder="Cari di keluaran…"
            className="flex-1 min-w-0 px-2 py-1 rounded-md hq-surface-recessed border border-hq-gunmetal/65 text-[12px] text-hq-platinum focus:outline-none focus:border-hq-gold-primary"
          />
          <span data-find-count className="text-[11px] font-mono text-hq-muted whitespace-nowrap">
            {query ? (found && found.of > 0 ? `${found.at || '?'}/${found.of}` : 'tidak ada') : ''}
          </span>
          <button type="button" className={TOOL_BUTTON} onClick={() => find(true)} aria-label="Hasil sebelumnya" title="Hasil sebelumnya (Shift+Enter)">
            <ChevronUp className="w-4 h-4" />
          </button>
          <button type="button" className={TOOL_BUTTON} onClick={() => find(false)} aria-label="Hasil berikutnya" title="Hasil berikutnya (Enter)">
            <ChevronDown className="w-4 h-4" />
          </button>
          <button type="button" className={TOOL_BUTTON} onClick={closeFind} aria-label="Tutup pencarian" title="Tutup pencarian (Esc)">
            <X className="w-4 h-4" />
          </button>
        </div>
      )}

      {(feed.truncated || dropped || gaps.length > 0) && (
        <div role="note" data-terminal-missing className="shrink-0 px-3 py-1 border-b border-amber-500/40 bg-[#2A2212] text-[11.5px] text-amber-200">
          {feed.truncated && <p data-terminal-truncated>Riwayat terpotong: keluaran paling lama sudah dibuang server.</p>}
          {dropped && <p data-terminal-dropped>Riwayat terpotong di layar: hanya {SCROLLBACK.toLocaleString('id-ID')} baris terakhir yang ditampilkan.</p>}
          {gaps.map((reason) => (
            <p key={reason} data-terminal-gap={reason}>Keluaran tidak lengkap: {GAP_LABEL[reason] ?? 'sebagian hilang.'}</p>
          ))}
        </div>
      )}

      {latest && (
        <div className="shrink-0 border-b border-hq-gunmetal/45 bg-[#0A131E] text-[11.5px]">
          <button type="button" onClick={() => setListed((l) => !l)} aria-expanded={listed} className="w-full flex items-center gap-2 px-3 py-1 text-left hover:bg-hq-steel/50 cursor-pointer">
            <span className="text-hq-muted whitespace-nowrap">Perintah ({feed.commands.length})</span>
            <code data-terminal-command className="flex-1 min-w-0 truncate text-hq-platinum">{latest.command}</code>
            <span data-terminal-result className={`whitespace-nowrap ${latest.status === 'exited' && latest.exit === 0 ? 'text-hq-green' : latest.status === 'running' ? 'text-hq-gold-primary' : 'text-hq-red'}`}>
              {commandResult(latest)}
            </span>
            {listed ? <ChevronUp aria-hidden="true" className="w-3.5 h-3.5 shrink-0" /> : <ChevronDown aria-hidden="true" className="w-3.5 h-3.5 shrink-0" />}
          </button>
          {listed && (
            <ol data-terminal-commands className="max-h-40 overflow-y-auto border-t border-hq-gunmetal/35">
              {feed.commands.map((c) => (
                <li key={c.seq}>
                  <button type="button" onClick={() => jump(c.seq)} title="Lompat ke keluaran perintah ini" className="w-full flex items-start gap-2 px-3 py-1 text-left hover:bg-hq-steel/60 cursor-pointer">
                    <code className="flex-1 min-w-0 whitespace-pre-wrap break-all text-hq-platinum">{c.command}</code>
                    <span className="text-hq-muted whitespace-nowrap">{commandResult(c)}</span>
                  </button>
                </li>
              ))}
            </ol>
          )}
        </div>
      )}

      <div className="relative flex-1 min-h-0 bg-[#05090F]">
        <div
          ref={host}
          data-terminal-screen
          onTouchStart={onTouchStart}
          onTouchMove={onTouchMove}
          className="absolute inset-y-2 left-3 right-1 overflow-hidden touch-none"
        />
        {plain && (
          <pre
            ref={textBox}
            tabIndex={0}
            data-terminal-plain
            aria-label="Keluaran sebagai teks biasa"
            style={{ fontSize: font }}
            className="absolute inset-0 m-0 overflow-auto bg-[#05090F] px-3 py-2 font-mono leading-snug text-hq-platinum whitespace-pre-wrap break-all select-text"
          >
            {asText}
          </pre>
        )}
        {!feed.hasOutput && (
          <p data-terminal-empty className="absolute inset-0 flex items-center justify-center px-6 text-center text-[12.5px] text-hq-muted pointer-events-none">
            {emptyText(feed, status)}
          </p>
        )}
        {(unseen || !atBottom) && !plain && (
          <button
            type="button"
            data-terminal-latest
            onClick={toLatest}
            className="absolute bottom-3 right-4 z-10 inline-flex items-center gap-1.5 rounded-full border border-hq-gold-warm bg-[#1A160E] px-3 py-1.5 text-[11.5px] font-medium text-hq-gold-primary shadow-lg cursor-pointer"
          >
            <ArrowDownToLine aria-hidden="true" className="w-3.5 h-3.5" />
            {unseen ? 'Keluaran baru' : 'Ke bawah'}
          </button>
        )}
        <span role="status" aria-live="polite" className={note ? 'absolute top-2 right-4 z-10 rounded-md border border-hq-gunmetal bg-hq-elevated px-2 py-1 text-[11.5px]' : 'sr-only'}>
          {note}
        </span>
      </div>

      <p className="shrink-0 flex items-center gap-1.5 px-3 py-1 border-t border-hq-gunmetal/45 bg-[#0B1622] text-[10.5px] text-hq-muted">
        <ShieldAlert aria-hidden="true" className="w-3 h-3 shrink-0" />
        <span className="truncate">Keluaran terminal bisa memuat informasi sensitif. Periksa sebelum disalin atau dibagikan.</span>
      </p>
    </div>
  );
}
