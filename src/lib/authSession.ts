// E05 Batch 5.1: a logout the server has not confirmed, and what the tabs of one browser tell each
// other about the login they share. Nothing here holds a token or a password: the login lives in
// the HttpOnly cookie only.

import { ApiError } from './api';

export const LOGOUT_PENDING_KEY = 'ahq.logout-pending.v1';
const CHANNEL = 'ahq.auth';

interface FlagStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

/** Only when the browser would not store the mark: then the page holds it itself. */
let held: string | null = null;

/** Kept until the server says the login has ended, so that a reload does not sign in again. */
export function markLogoutPending(store: FlagStore, principal: string | null): void {
  const mark = JSON.stringify({ principal });
  try {
    store.setItem(LOGOUT_PENDING_KEY, mark);
    held = null;
  } catch {
    held = mark;
  }
}

export function pendingLogout(store: FlagStore): { principal: string | null } | null {
  let raw: string | null = null;
  try {
    raw = store.getItem(LOGOUT_PENDING_KEY) ?? held;
  } catch {
    raw = held;
  }
  if (raw === null) return null;
  try {
    const { principal } = JSON.parse(raw) as { principal?: unknown };
    return { principal: typeof principal === 'string' ? principal : null };
  } catch {
    return { principal: null };
  }
}

export function clearLogoutPending(store: FlagStore): void {
  held = null;
  try {
    store.removeItem(LOGOUT_PENDING_KEY);
  } catch {
    /* nothing was kept */
  }
}

/** Another tab settled the logout: what only this page held of it is over. */
export function forgetHeldMark(): void {
  held = null;
}

/**
 * `superseded`: the browser holds a newer login, which replaced the one that was to end.
 * Not confirmed: `held` = the server took the request and keeps refusing the login, also after a
 * restart; `volatile` = it took it but could keep it in memory only; `unreached` = no answer of the
 * server says that it took it.
 */
export type LogoutOutcome = 'confirmed' | 'superseded' | 'held' | 'volatile' | 'unreached';

export const endsMark = (outcome: LogoutOutcome) =>
  outcome === 'confirmed' || outcome === 'superseded';

/** Only the server's word ends a logout. */
export async function attemptLogout(
  store: FlagStore,
  send: (principal: string | null) => Promise<unknown>,
): Promise<LogoutOutcome> {
  const pending = pendingLogout(store);
  // Without a mark nobody asked for it (any more): it would end whoever is signed in now.
  if (!pending) return 'superseded';
  const answer = send(pending.principal);
  // Not sent at all: a sign-in came first, and it has taken the mark with it.
  if ((await answer.catch(() => null)) === null) {
    const skipped = await answer.then(() => true, () => false);
    if (skipped) return 'superseded';
  }
  const outcome = await answer.then(
    (answer): LogoutOutcome =>
      (answer as { logged_out?: unknown } | null)?.logged_out === true ? 'confirmed' : 'unreached',
    (err): LogoutOutcome => {
      if (!(err instanceof ApiError)) return 'unreached';
      if (err.code === 'LOGOUT_UNCONFIRMED') return err.held === false ? 'volatile' : 'held';
      // No login left that could be ended.
      if (err.status === 401) return 'confirmed';
      return err.code === 'IDENTITY_CHANGED' ? 'superseded' : 'unreached';
    },
  );
  if (endsMark(outcome)) clearLogoutPending(store);
  return outcome;
}

/** `logout`: a tab signed out. `logged-out`: the server confirmed it. `login`: somebody signed in. */
export type AuthSignal = 'logout' | 'logged-out' | 'login';

/** The signal carries its name only; who is signed in is asked of the server. */
export function authChannel(heard: (signal: AuthSignal) => void) {
  if (typeof BroadcastChannel === 'undefined') return { post() {}, close() {} };
  const channel = new BroadcastChannel(CHANNEL);
  channel.onmessage = (e) => {
    if (e.data === 'logout' || e.data === 'logged-out' || e.data === 'login') heard(e.data);
  };
  return {
    post: (signal: AuthSignal) => channel.postMessage(signal),
    close: () => channel.close(),
  };
}
