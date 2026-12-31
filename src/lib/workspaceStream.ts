// One state for Office, Communication, Multi-Agent and the HUD (E05.02). It is what the server told,
// frame by frame; nothing here invents a status. A missing number means a new snapshot is needed.
import type { ServerAttentionItem, ServerCounts, ServerSession } from './api';

export interface WorkspaceState {
  /** connecting: nothing yet; live: the stream is current; stale: what is shown may be old. */
  link: 'connecting' | 'live' | 'stale';
  /** Number of the last frame of this connection. */
  seq: number;
  /** Summaries by session id, without transcripts. */
  sessions: Record<string, ServerSession>;
  attention: ServerAttentionItem[];
  /** Over all sessions, also those not loaded. null = not told yet. */
  counts: ServerCounts | null;
  /** Where older sessions start; null = all are loaded. */
  next: string | null;
  executor: string | null;
}

export function emptyWorkspace(): WorkspaceState {
  return {
    link: 'connecting', seq: 0, sessions: {}, attention: [], counts: null, next: null, executor: null,
  };
}

interface Frame {
  kind: string;
  seq?: number;
  sessions?: ServerSession[];
  attention?: { items: ServerAttentionItem[] };
  counts?: ServerCounts;
  next?: string | null;
  executor?: string;
}

const newer = (held: ServerSession | undefined, told: ServerSession) =>
  !held || (told.registry_rev ?? 0) >= (held.registry_rev ?? 0);

export function applyFrame(
  state: WorkspaceState,
  raw: unknown,
): { state: WorkspaceState; resync: boolean } {
  const frame = raw as Frame | null;
  const same = { state, resync: false };
  if (!frame || typeof frame.kind !== 'string') return same;
  if (frame.kind === 'snapshot') {
    return {
      resync: false,
      state: {
        link: 'live',
        seq: frame.seq ?? 1,
        sessions: Object.fromEntries((frame.sessions ?? []).map((s) => [s.id, s])),
        attention: frame.attention?.items ?? [],
        counts: frame.counts ?? null,
        next: frame.next ?? null,
        executor: frame.executor ?? null,
      },
    };
  }
  if (frame.kind !== 'delta' || typeof frame.seq !== 'number') return same;
  // Said before.
  if (state.link === 'live' && frame.seq <= state.seq) return same;
  // Nothing to build on, or something in between is missing.
  if (state.link !== 'live' || frame.seq !== state.seq + 1) {
    return { resync: true, state: { ...state, link: 'stale' } };
  }
  const sessions = { ...state.sessions };
  for (const told of frame.sessions ?? []) {
    if (newer(sessions[told.id], told)) sessions[told.id] = told;
  }
  return {
    resync: false,
    state: {
      ...state,
      seq: frame.seq,
      sessions: frame.sessions ? sessions : state.sessions,
      attention: frame.attention?.items ?? state.attention,
      counts: frame.counts ?? state.counts,
      executor: frame.executor ?? state.executor,
    },
  };
}

/** Older sessions, asked for. What the stream told is at least as new and stays. */
export function applyPage(
  state: WorkspaceState,
  page: { sessions: ServerSession[]; next: string | null; counts?: ServerCounts },
  asked?: string,
): WorkspaceState {
  // A new snapshot moved the start of what is older: this page would leave a hole.
  if (asked !== undefined && state.next !== asked) return state;
  const sessions = { ...state.sessions };
  for (const s of page.sessions) {
    if (!sessions[s.id]) sessions[s.id] = s;
  }
  return { ...state, sessions, next: page.next };
}

export function orderedSessions(state: WorkspaceState): ServerSession[] {
  return Object.values(state.sessions).sort(
    (a, b) => b.created_ms - a.created_ms || b.id.localeCompare(a.id),
  );
}

/** Answers can arrive out of order: an older one, or one from before an attempt ended, is dropped. */
export function keepNewer(held: ServerSession | undefined, told: ServerSession): ServerSession {
  if (!held) return told;
  if ((told.registry_rev ?? 0) < (held.registry_rev ?? 0)) return held;
  const reopened = held.attempts?.some(
    (h) => h.terminal && told.attempts?.some((t) => t.attempt_id === h.attempt_id && !t.terminal),
  );
  if (reopened) return held;
  // An answer to a command carries no number: the one already known stays.
  return told.ordinal === undefined && held.ordinal !== undefined ? { ...told, ordinal: held.ordinal } : told;
}

/**
 * The summary says where a session stands; the fetched detail has its transcript. A detail that is
 * newer than the summary is used as it is.
 */
export function mergeSession(summary: ServerSession, detail?: ServerSession): ServerSession {
  if (!detail) return summary;
  // A detail never takes the number, and so the name, away.
  if ((detail.registry_rev ?? 0) > (summary.registry_rev ?? 0)) return { ...detail, ordinal: summary.ordinal ?? detail.ordinal };
  const told = summary.attempt;
  const attempts = detail.attempts?.map((a) =>
    told && a.attempt_id === told.attempt_id ? { ...a, phase: told.phase, terminal: told.terminal } : a,
  );
  // The Attention Manager decides whether anything is still asked (E04.07).
  const asks = summary.attention?.some((i) => i.kind === 'permission') ?? false;
  // The stream does not resend a session for a heartbeat alone, so the detail may know a later one.
  const seen = detail.lifecycle?.executor?.last_heartbeat_ms ?? 0;
  const executor = summary.lifecycle?.executor;
  const lifecycle =
    summary.lifecycle && executor && seen > (executor.last_heartbeat_ms ?? 0)
      ? { ...summary.lifecycle, executor: { ...executor, last_heartbeat_ms: seen } }
      : summary.lifecycle;
  return {
    ...detail,
    ...summary,
    ...(lifecycle === undefined ? {} : { lifecycle }),
    attempts,
    pending_permissions: asks ? detail.pending_permissions : [],
  };
}

/** Changes exactly when the detail of a session would show something else. */
export function detailSignature(s: ServerSession): string {
  return JSON.stringify([
    s.registry_rev,
    s.status,
    s.attempt?.attempt_id,
    s.attempt?.phase,
    s.queue?.position,
    s.queue?.reason,
    s.lifecycle?.runtime_state,
    s.lifecycle?.failure?.code,
    s.attention?.map((i) => `${i.id}:${i.state}`),
  ]);
}
