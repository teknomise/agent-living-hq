// What the conversation keeps in the browser only: unsent drafts and whether the view follows.
import type { SessionDraftState } from '../types/agentHq';
import { DRAFTS_KEY, SENDS_KEY } from './forgetAccount';

interface Store {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

/** Drafts of this tab, by session id. Local data, never authoritative. */
export function loadDrafts(store: Store): Record<string, SessionDraftState> {
  try {
    const kept = JSON.parse(store.getItem(DRAFTS_KEY) ?? '{}');
    return kept && typeof kept === 'object' ? kept : {};
  } catch {
    return {};
  }
}

export function saveDrafts(store: Store, drafts: Record<string, SessionDraftState>): void {
  try {
    const worth = Object.entries(drafts).filter(([, d]) => d.text || d.attachedFile);
    store.setItem(DRAFTS_KEY, JSON.stringify(Object.fromEntries(worth)));
  } catch {
    /* storage unavailable or full: the page still holds them */
  }
}

/** The server has this instruction: a draft that still holds it would send it a second time. */
export function dropSentDraft(
  drafts: Record<string, SessionDraftState>,
  sessionId: string,
  text: string,
): Record<string, SessionDraftState> {
  return drafts[sessionId]?.text.trim() === text ? { ...drafts, [sessionId]: { text: '', attachedFile: null } } : drafts;
}

/** The view is at its end, so new content may move it. */
export function atBottom(box: { scrollTop: number; clientHeight: number; scrollHeight: number }): boolean {
  return box.scrollHeight - box.scrollTop - box.clientHeight <= 48;
}

/** Enter sends; Shift+Enter, and Enter while a word is still being composed, do not. */
export function sendsOnEnter({ key: pressed, shiftKey, nativeEvent }: { key: string; shiftKey: boolean; nativeEvent?: { isComposing?: boolean } }): boolean {
  return pressed === 'Enter' && !shiftKey && !nativeEvent?.isComposing;
}

/** An instruction this tab sent and has no answer for. Kept with the tab, like its draft. */
export interface Send {
  id: string;
  sessionId: string;
  prompt: string;
  /** The attempt the words were written after. */
  after?: string;
}

export function loadSends(store: Pick<Store, 'getItem'>): Send[] {
  try {
    const kept = JSON.parse(store.getItem(SENDS_KEY) ?? '[]');
    return Array.isArray(kept) ? kept : [];
  } catch {
    return [];
  }
}

function saveSends(store: Pick<Store, 'setItem'> & { removeItem(key: string): void }, sends: Send[]): void {
  try {
    if (sends.length === 0) store.removeItem(SENDS_KEY);
    else store.setItem(SENDS_KEY, JSON.stringify(sends));
  } catch {
    /* storage unavailable: the page still knows */
  }
}

type SendStore = Pick<Store, 'getItem' | 'setItem'> & { removeItem(key: string): void };

export function rememberSend(store: SendStore, send: Send): void {
  saveSends(store, [...loadSends(store).filter((s) => s.id !== send.id), send]);
}

export function forgetSend(store: SendStore, id: string): void {
  saveSends(store, loadSends(store).filter((s) => s.id !== id));
}
