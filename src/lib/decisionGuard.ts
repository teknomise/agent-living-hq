// Where a decision may go. Pure. The request id, the attempt and the server's command ledger are what
// keep a command on its target; this is what the browser checks before it sends one on old data, and
// how it keeps answered cards from shifting the others.
import type { ServerPermission, ServerSession } from './api';

/** `fresh` was read from the server just now, so the server has checked the session is the caller's. */
export function stopStillMeant(fresh: ServerSession, attemptId: string | null): boolean {
  const last = fresh.attempts?.at(-1);
  // The read answers even when the Executor does not: then the server says it cannot stop.
  return Boolean(attemptId && last && last.attempt_id === attemptId && !last.terminal && fresh.lifecycle?.actions.stop.available);
}

export function rejectStillMeant(fresh: ServerSession, requestId: string): ServerPermission | undefined {
  return fresh.lifecycle?.actions.answer_permission.available ? fresh.pending_permissions?.find((p) => p.id === requestId) : undefined;
}

export interface Place<T> {
  item: T;
  /** No longer asked. It stays where it was, without buttons that do anything. */
  done: boolean;
}

/** The order the requests were first seen in. All answered: nothing is kept. */
export function keepPlaces<T extends { id: string }>(before: Place<T>[], asked: T[]): Place<T>[] {
  if (asked.length === 0) return [];
  const now = new Map(asked.map((item) => [item.id, item]));
  const kept = before.map(({ item }) => {
    const still = now.get(item.id);
    now.delete(item.id);
    return { item: still ?? item, done: !still };
  });
  return [...kept, ...[...now.values()].map((item) => ({ item, done: false }))];
}
