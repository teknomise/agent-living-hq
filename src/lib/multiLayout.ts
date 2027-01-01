// E05.06: which session is in which panel of the Multi-Agent workspace. Pure: only session ids and
// view settings, never anything a session said. Kept per account in the browser; what an account
// may still read is decided by the server each time.

export type Mode = 'split' | 'grid' | 'focus';

export interface Layout {
  mode: Mode;
  /** Four places; split shows the first two. */
  slots: (string | null)[];
  active: number;
  /** Width of the left panel of the split view. */
  ratio: number;
}

export const EMPTY_LAYOUT: Layout = { mode: 'split', slots: [null, null, null, null], active: 0, ratio: 0.5 };

const SHOWN: Record<Mode, number[]> = { split: [0, 1], grid: [0, 1, 2, 3], focus: [0, 1, 2, 3] };
const clamp = (ratio: number) => (Number.isFinite(ratio) ? Math.min(0.72, Math.max(0.28, ratio)) : 0.5);

export const shownSlots = (l: Layout): number[] => SHOWN[l.mode];

export function setMode(l: Layout, mode: Mode): Layout {
  return { ...l, mode, active: SHOWN[mode].includes(l.active) ? l.active : 0 };
}

export const setRatio = (l: Layout, ratio: number): Layout => ({ ...l, ratio: clamp(ratio) });

export const activate = (l: Layout, at: number): Layout => (l.active === at ? l : { ...l, active: at });

export function swap(l: Layout, a: number, b: number): Layout {
  const slots = [...l.slots];
  [slots[a], slots[b]] = [slots[b], slots[a]];
  return { ...l, slots };
}

/** Put `sessionId` at `at`. Where it is somewhere else already, the two change places. */
export function assign(l: Layout, at: number, sessionId: string): Layout {
  const from = l.slots.indexOf(sessionId);
  if (from >= 0) return { ...swap(l, from, at), active: at };
  const slots = [...l.slots];
  slots[at] = sessionId;
  return { ...l, slots, active: at };
}

/** Show `sessionId`: where it is, else in the first empty panel, else in the active one. */
export function add(l: Layout, sessionId: string): Layout {
  const from = l.slots.indexOf(sessionId);
  if (from >= 0 && SHOWN[l.mode].includes(from)) return activate(l, from);
  const empty = SHOWN[l.mode].find((i) => l.slots[i] === null);
  return assign(l, empty ?? l.active, sessionId);
}

/** The panel is emptied. The session itself goes on. */
export function remove(l: Layout, at: number): Layout {
  const slots = [...l.slots];
  slots[at] = null;
  return { ...l, slots };
}

export function drop(l: Layout, sessionId: string): Layout {
  const at = l.slots.indexOf(sessionId);
  return at < 0 ? l : remove(l, at);
}

/** There is one live stream: for the active panel if it runs, else for the first shown that does. */
export function streamTarget(l: Layout, runs: (sessionId: string) => boolean): string | null {
  const order = [l.active, ...SHOWN[l.mode]];
  for (const i of order) {
    const id = l.slots[i];
    if (id && SHOWN[l.mode].includes(i) && runs(id)) return id;
  }
  return null;
}

export function parseLayout(raw: string | null): Layout {
  try {
    const kept = JSON.parse(raw ?? 'null') as Partial<Layout> | null;
    if (!kept) return EMPTY_LAYOUT;
    const mode: Mode = kept.mode === 'grid' || kept.mode === 'focus' ? kept.mode : 'split';
    const seen = new Set<string>();
    const slots = EMPTY_LAYOUT.slots.map((_, i) => {
      const id = kept.slots?.[i];
      if (typeof id !== 'string' || !id || seen.has(id)) return null;
      seen.add(id);
      return id;
    });
    const active = SHOWN[mode].includes(kept.active as number) ? (kept.active as number) : 0;
    return { mode, slots, active, ratio: clamp(kept.ratio as number) };
  } catch {
    return EMPTY_LAYOUT;
  }
}

const key = (principal: string) => `ahq.multi.v1.${principal}`;

export function loadLayout(store: Pick<Storage, 'getItem'>, principal: string): Layout {
  try {
    return parseLayout(store.getItem(key(principal)));
  } catch {
    return EMPTY_LAYOUT;
  }
}

export function saveLayout(store: Pick<Storage, 'setItem'>, principal: string, l: Layout): void {
  try {
    store.setItem(key(principal), JSON.stringify({ mode: l.mode, slots: l.slots, active: l.active, ratio: l.ratio }));
  } catch {
    /* storage unavailable: the layout is simply not remembered */
  }
}
