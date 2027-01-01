// E05.06: several sessions side by side. It decides only what is shown where; sessions, their
// state and every command come from the same places as in the Communication workspace.
import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from 'react';
import { ArrowLeftRight, BellRing, Columns2, LayoutGrid, PanelRight, Plus } from 'lucide-react';
import type { AgentSession, AttentionRequest } from '../types/agentHq';
import { activate, add, assign, remove, setMode, setRatio, shownSlots, swap, type Layout, type Mode } from '../lib/multiLayout';
import { getUnresolvedRequests, getUnresolvedRequestsForSession } from '../lib/attention';
import { AgentAvatar } from './AgentAvatar';
import { MultiPanel, type PanelShared } from './MultiPanel';
import { SessionPicker } from './SessionPicker';

export const MODES: { id: Mode; label: string; icon: typeof Columns2 }[] = [
  { id: 'split', label: 'Split', icon: Columns2 },
  { id: 'grid', label: 'Grid', icon: LayoutGrid },
  { id: 'focus', label: 'Focus', icon: PanelRight },
];

/** Below this width one panel is shown at a time. */
const NARROW = '(max-width: 899px)';

function useNarrow(): boolean {
  const [narrow, setNarrow] = useState(() => window.matchMedia(NARROW).matches);
  useEffect(() => {
    const query = window.matchMedia(NARROW);
    const change = () => setNarrow(query.matches);
    query.addEventListener('change', change);
    return () => query.removeEventListener('change', change);
  }, []);
  return narrow;
}

interface Props extends PanelShared {
  sessions: AgentSession[];
  layout: Layout;
  onLayout: (next: Layout) => void;
  /** A panel was chosen: the other modes show the same session. */
  onSelect: (sessionId: string) => void;
  hasMore: boolean;
  onLoadMore: () => void;
  /** The panel the picker fills; null = closed. */
  picking: number | null;
  onPick: (panel: number | null) => void;
  /** A request of a session that is in no panel: it is offered, never forced on the user. */
  offered: AttentionRequest | null;
  onDismissOffered: () => void;
}

export function MultiAgentWorkspace(props: Props) {
  const { sessions, layout, onLayout, onSelect, picking, onPick } = props;
  const narrow = useNarrow();
  const [enlarged, setEnlarged] = useState<number | null>(null);
  const area = useRef<HTMLDivElement>(null);
  const shown = shownSlots(layout);
  const byId = new Map(sessions.map((s) => [s.id, s]));
  const nameAt = (i: number) => {
    const id = layout.slots[i];
    return (id ? byId.get(id)?.agentName : null) ?? `panel ${i + 1} (kosong)`;
  };
  // Another panel was chosen (from Needs You, or by number): the enlargement follows it, so that
  // what was chosen is what is seen.
  const gone = enlarged !== null && (!shown.includes(enlarged) || !layout.slots[enlarged] || enlarged !== layout.active);
  // Sessions that ask for a human and are in none of the panels on show.
  const outside = [...new Set(getUnresolvedRequests(props.attentionRequests).map((r) => r.sessionId))].filter(
    (id) => byId.has(id) && !shown.some((i) => layout.slots[i] === id),
  );
  const [needsOnly, setNeedsOnly] = useState(false);

  // What was enlarged is no longer there to be enlarged.
  useEffect(() => {
    if (gone) setEnlarged(null);
  }, [gone]);

  // Escape undoes the enlargement, wherever the focus is. A menu or the picker takes it first.
  useEffect(() => {
    if (enlarged === null || picking !== null) return;
    const undo = (event: globalThis.KeyboardEvent) => {
      const { key: pressed, defaultPrevented } = event;
      if (pressed === 'Escape' && !defaultPrevented) setEnlarged(null);
    };
    window.addEventListener('keydown', undo);
    return () => window.removeEventListener('keydown', undo);
  }, [enlarged, picking]);

  const choose = (next: Layout) => {
    onLayout(next);
    const id = next.slots[next.active];
    if (id) onSelect(id);
  };

  const empty = (i: number) => (
    <section
      data-panel={i}
      data-empty
      aria-label={`Panel ${i + 1}: kosong`}
      className="h-full w-full min-h-0 flex items-center justify-center rounded-lg border border-dashed border-hq-gunmetal/70 bg-[#0B1622] p-2"
    >
      <button
        type="button"
        onClick={() => onPick(i)}
        className="inline-flex items-center gap-2 rounded-lg border border-hq-gunmetal/70 bg-[#122232] hover:border-hq-gold-primary px-3 py-2 text-[12.5px] text-hq-platinum cursor-pointer"
      >
        <Plus aria-hidden="true" className="w-4 h-4 text-hq-gold-primary" />
        Pilih sesi untuk panel {i + 1}
      </button>
    </section>
  );

  const panel = (i: number, compact = false) => {
    const id = layout.slots[i];
    if (!id) return empty(i);
    const session = byId.get(id);
    if (!session) {
      return (
        <section data-panel={i} data-loading aria-label={`Panel ${i + 1}: memuat`} className="h-full w-full flex flex-col items-center justify-center gap-2 rounded-lg border border-hq-gunmetal/60 bg-[#0B1622]">
          <p role="status" className="text-[12.5px] text-hq-muted">Memuat sesi…</p>
          <button type="button" onClick={() => onLayout(remove(layout, i))} className="text-[11.5px] text-hq-muted hover:text-hq-platinum underline cursor-pointer">
            Keluarkan dari panel
          </button>
        </section>
      );
    }
    return (
      <MultiPanel
        key={id}
        {...props}
        index={i}
        session={session}
        active={layout.active === i}
        enlarged={enlarged === i}
        compact={compact}
        dense={narrow || (layout.mode === 'grid' && enlarged !== i)}
        others={shown.filter((o) => o !== i).map((o) => ({ index: o, label: nameAt(o) }))}
        onActivate={() => choose(activate(layout, i))}
        onEnlarge={() => {
          choose(activate(layout, i));
          setEnlarged((e) => (e === i ? null : i));
        }}
        onRemove={() => onLayout(remove(layout, i))}
        onReplace={() => onPick(i)}
        onSwap={(o) => {
          choose(activate(swap(layout, i, o), o));
          setEnlarged((e) => (e === i ? o : e));
        }}
      />
    );
  };

  const drag = (event: PointerEvent<HTMLDivElement>) => {
    const box = area.current?.getBoundingClientRect();
    if (!box || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
    onLayout(setRatio(layout, (event.clientX - box.left) / box.width));
  };
  const nudge = (event: KeyboardEvent) => {
    const { key: pressed } = event;
    const step = pressed === 'ArrowLeft' ? -0.02 : pressed === 'ArrowRight' ? 0.02 : 0;
    if (!step && pressed !== 'Home') return;
    event.preventDefault();
    onLayout(setRatio(layout, step ? layout.ratio + step : 0.5));
  };

  // Alt+1..4 go to a panel.
  const onShortcut = (event: KeyboardEvent) => {
    const { altKey, code } = event;
    const at = altKey ? ['Digit1', 'Digit2', 'Digit3', 'Digit4'].indexOf(code) : -1;
    if (at >= 0 && shown.includes(at)) {
      event.preventDefault();
      choose(activate(layout, at));
      setEnlarged((e) => (e === null || !layout.slots[at] ? null : at));
      requestAnimationFrame(() => area.current?.querySelector<HTMLElement>(`[data-panel="${at}"] button`)?.focus());
    }
  };

  // One grid for every arrangement: a panel that stays is moved by style only, so that it keeps its
  // place in the conversation, its focus and a send under way.
  /** The one panel that covers the whole area: on a narrow screen, or enlarged for a while. */
  const solo = narrow ? layout.active : gone ? null : enlarged;
  const { mode } = layout;
  const beside = shown.filter((i) => i !== layout.active);
  const grid: CSSProperties =
    mode === 'split'
      ? { gridTemplateColumns: `minmax(0, ${layout.ratio * 100}fr) 10px minmax(0, ${(1 - layout.ratio) * 100}fr)`, gridTemplateRows: 'minmax(0, 1fr)' }
      : mode === 'grid'
        ? { gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gridTemplateRows: 'repeat(2, minmax(0, 1fr))', gap: 8 }
        : { gridTemplateColumns: 'minmax(0, 67fr) minmax(0, 33fr)', gridTemplateRows: 'repeat(3, minmax(0, 1fr))', gap: 8 };
  const place = (i: number): CSSProperties => {
    if (mode === 'split') return { gridColumn: i === 0 ? 1 : 3, gridRow: 1 };
    if (mode === 'grid') return { gridColumn: (i % 2) + 1, gridRow: i < 2 ? 1 : 2 };
    return i === layout.active ? { gridColumn: 1, gridRow: '1 / span 3' } : { gridColumn: 2, gridRow: beside.indexOf(i) + 1 };
  };
  const slot = (i: number) => (
    <div
      key={`slot-${i}`}
      className={`min-w-0 min-h-0 ${solo === i ? 'absolute inset-0 z-10' : solo !== null ? 'invisible' : ''}`}
      style={solo === i ? undefined : place(i)}
    >
      {panel(i, mode === 'focus' && solo === null && i !== layout.active && Boolean(layout.slots[i]))}
    </div>
  );
  const separator = (
    <div
      key="separator"
      role="separator"
      aria-orientation="vertical"
      aria-label="Pembatas panel"
      aria-valuenow={Math.round(layout.ratio * 100)}
      aria-valuemin={28}
      aria-valuemax={72}
      tabIndex={0}
      onKeyDown={nudge}
      onDoubleClick={() => onLayout(setRatio(layout, 0.5))}
      onPointerDown={(e) => {
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={drag}
      style={{ gridColumn: 2, gridRow: 1 }}
      className={`relative flex items-center justify-center cursor-col-resize touch-none group focus:outline-none ${solo !== null ? 'invisible' : ''}`}
    >
      <span aria-hidden="true" className="w-0.5 h-full bg-hq-gunmetal/60 group-hover:bg-hq-gold-warm group-focus-visible:bg-hq-gold-primary" />
      <button
        type="button"
        aria-label="Tukar posisi panel"
        title="Tukar posisi panel"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => e.stopPropagation()}
        onClick={() => choose(activate(swap(layout, 0, 1), layout.active === 0 ? 1 : 0))}
        className="absolute top-1/2 -translate-y-1/2 z-10 p-1 rounded-md border border-hq-gunmetal/80 bg-[#122232] text-hq-muted hover:text-hq-gold-primary cursor-pointer"
      >
        <ArrowLeftRight className="w-3.5 h-3.5" />
      </button>
    </div>
  );

  const offeredName = props.offered ? (byId.get(props.offered.sessionId)?.agentName ?? 'Sebuah sesi') : '';
  const nothing = layout.slots.every((s) => s === null);

  return (
    <div data-multi data-mode={layout.mode} onKeyDown={onShortcut} className="relative flex-1 min-h-0 flex flex-col bg-hq-deep">
      <div className="shrink-0 flex items-center justify-between gap-2 px-2.5 py-1.5 border-b border-hq-gunmetal/55 bg-[#0B1622]">
        {narrow ? (
          <div role="group" aria-label="Panel" className="flex items-center gap-1 min-w-0 overflow-x-auto">
            {[0, 1, 2, 3].map((i) => {
              const id = layout.slots[i];
              return (
                <button
                  key={i}
                  type="button"
                  aria-pressed={layout.active === i}
                  aria-label={`Panel ${i + 1}: ${id ? (byId.get(id)?.agentName ?? 'memuat') : 'kosong'}`}
                  onClick={() => {
                    // A phone has room for one: any of the four places can be shown.
                    choose({ ...layout, mode: i > 1 && layout.mode === 'split' ? 'grid' : layout.mode, active: i });
                    if (!id) onPick(i);
                  }}
                  className={`relative shrink-0 h-10 w-10 flex items-center justify-center rounded-lg border cursor-pointer ${
                    layout.active === i ? 'border-hq-gold-primary' : 'border-hq-gunmetal/60'
                  }`}
                >
                  {id ? <AgentAvatar sessionId={id} size={32} /> : <Plus aria-hidden="true" className="w-4 h-4 text-hq-muted" />}
                  {id && getUnresolvedRequestsForSession(props.attentionRequests, id).length > 0 && (
                    <span data-slot-attention className="absolute -top-1 -right-1 h-3 w-3 rounded-full bg-amber-400 border border-hq-deep">
                      <span className="sr-only">perlu perhatian</span>
                    </span>
                  )}
                </button>
              );
            })}
          </div>
        ) : (
          <div role="group" aria-label="Susunan panel" className="inline-flex rounded-lg border border-hq-gunmetal/70 p-0.5">
            {MODES.map(({ id, label, icon: Icon }) => (
              <button
                key={id}
                type="button"
                aria-pressed={layout.mode === id}
                onClick={() => {
                  setEnlarged(null);
                  choose(setMode(layout, id));
                }}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-[12px] font-medium cursor-pointer ${
                  layout.mode === id ? 'bg-[#2A2213] text-hq-gold-primary' : 'text-hq-muted hover:text-hq-platinum'
                }`}
              >
                <Icon aria-hidden="true" className="w-3.5 h-3.5" />
                {label}
              </button>
            ))}
          </div>
        )}
        {outside.length > 0 && (
          <button
            type="button"
            data-outside={outside.length}
            onClick={() => {
              setNeedsOnly(true);
              onPick(shown.find((i) => !layout.slots[i]) ?? layout.active);
            }}
            className="ml-auto shrink-0 inline-flex items-center gap-1.5 rounded-lg border border-amber-500/70 bg-[#2A2212] px-2.5 py-1.5 text-[12px] font-semibold text-amber-300 cursor-pointer"
          >
            <BellRing aria-hidden="true" className="w-3.5 h-3.5" />
            {outside.length} <span className="max-sm:sr-only">perlu Anda di luar panel</span>
          </button>
        )}
        <button
          type="button"
          onClick={() => onPick(shown.find((i) => !layout.slots[i]) ?? layout.active)}
          className="shrink-0 inline-flex items-center gap-1.5 rounded-lg border border-hq-gunmetal/70 bg-[#122232] hover:border-hq-gold-primary px-2.5 py-1.5 text-[12px] font-medium text-hq-platinum cursor-pointer"
        >
          <Plus aria-hidden="true" className="w-3.5 h-3.5 text-hq-gold-primary" />
          Pilih sesi
        </button>
      </div>

      {props.offered && (
        <div role="status" data-offered className="shrink-0 flex flex-wrap items-center gap-2 px-3 py-1.5 border-b border-amber-500/50 bg-[#2A2212] text-[12px] text-hq-platinum">
          <span className="min-w-0 truncate">{offeredName} membutuhkan perhatian dan belum ada di panel.</span>
          <button
            type="button"
            onClick={() => {
              choose(add(layout, props.offered!.sessionId));
              props.onDismissOffered();
            }}
            className="font-semibold text-hq-gold-primary underline cursor-pointer"
          >
            Tampilkan
          </button>
          <button type="button" onClick={props.onDismissOffered} className="text-hq-muted hover:text-hq-platinum cursor-pointer">
            Nanti
          </button>
        </div>
      )}

      {nothing && (
        <p data-empty-state className="shrink-0 px-4 pt-3 text-center text-[12.5px] text-hq-muted">
          {sessions.length === 0
            ? 'Belum ada sesi. Buat sesi dari Comms, lalu tampilkan di sini.'
            : 'Pilih sesi untuk dipantau berdampingan. Mengeluarkan panel tidak menghentikan agen.'}
        </p>
      )}

      <div className="flex-1 min-h-0 flex flex-col p-2">
        <div ref={area} className="relative flex-1 min-h-0 grid" style={grid}>
          {mode === 'split' ? [slot(0), separator, slot(1)] : shown.map(slot)}
        </div>
      </div>

      {picking !== null && (
        <SessionPicker
          sessions={sessions}
          attentionRequests={props.attentionRequests}
          slots={layout.slots}
          target={picking}
          hasMore={props.hasMore}
          onLoadMore={props.onLoadMore}
          initialFilter={needsOnly ? 'needs' : 'all'}
          onClose={() => {
            setNeedsOnly(false);
            onPick(null);
          }}
          onChoose={(id) => {
            const mode = picking > 1 && layout.mode === 'split' ? 'grid' : layout.mode;
            choose(assign({ ...layout, mode }, picking, id));
            setNeedsOnly(false);
            onPick(null);
          }}
        />
      )}
    </div>
  );
}
