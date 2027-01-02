import type { ServerContinuity } from './continuity';
// E02 frontend API client: cookie-authenticated calls to the Control
// Plane only. Session credentials live exclusively in the HttpOnly
// cookie (never JS-readable storage). Mutations carry the CSRF header.

export interface MeInfo {
  principal: string;
  workspace_id: string | null;
}

export interface WorkspaceInfo {
  id: string;
  name: string;
  canonical_path: string;
}

export interface AgentProfileInfo {
  principal: string;
  display_name: string;
  routing: unknown;
  revision: number;
  provenance: string;
}

/** Backend (Control Plane + database) health, distinct from any agent session. */
export type BackendStatus = 'ok' | 'degraded' | 'unreachable';

export interface HealthInfo {
  status: string;
  journal: boolean;
}

export function backendStatusFrom(health: HealthInfo | null): BackendStatus {
  if (!health) return 'unreachable';
  return health.status === 'ok' && health.journal ? 'ok' : 'degraded';
}

/** E03 server records (see backend/src/sessions_api.rs). Nothing here is derived in the browser. */
export interface ServerEvidenceFile {
  path: string;
  size: number;
  sha256: string;
  before_sha256?: string | null;
}
export interface ServerEvidence {
  added: ServerEvidenceFile[];
  modified: ServerEvidenceFile[];
  removed: string[];
  unchanged_count: number;
  truncated: boolean;
}
export interface ServerWorkContext {
  objective?: string;
  scope?: string;
  acceptance?: string;
  task_revision?: number;
  agent_profile?: { principal?: string; revision?: number };
}
export interface ServerAcceptance {
  status: string;
  note: string;
}

export interface ServerAttempt {
  /** Perubahan berkas yang diukur server (sebelum vs sesudah); null = belum ada. */
  evidence?: ServerEvidence | null;
  attempt_id: string;
  attempt_no: number;
  executor_session_id: string | null;
  command_id: string;
  prompt: string;
  /** Executor-reported phase: EXECUTING | RUNNING | RECONCILED_RUNNING | COMPLETED | FAILED | CANCELLED | CANCEL_UNVERIFIED | UNKNOWN */
  phase: string;
  terminal: boolean;
  /** R2A: true while the attempt is unresolved (running, unknown, cancel_unverified). */
  blocks_new_execution?: boolean;
  /** R2A: null = no stop requested; false = requested but NOT verified; true = verified. */
  stop_verified?: boolean | null;
  native_session_id: string | null;
  started_ms: number;
  ended_ms: number | null;
  last_seq: number;
  /** Full persisted transcript; only present once the attempt is terminal. */
  output: string | null;
  output_truncated: boolean;
  exit: { success?: boolean; code?: number | null; signal?: number | null } | null;
  report: Record<string, unknown> | null;
  spawn_count: number;
}

export interface ServerPermission {
  id: string;
  action: string;
  /** The attempt that asks; sent back with the answer so it never reaches a later one. */
  attempt_id?: string | null;
  resources?: string[];
  message?: string;
  metadata?: { files?: Array<{ file?: string; patch?: string }> } & Record<string, unknown>;
}

/** E04.02: what is known about the runtime right now. A view; `status` decides what has ended. */
export interface ServerLifecycle {
  /** queued | not_started | initializing | starting | running | waiting_permission | stopping | force_stopping | verifying_stop | unverified | ended */
  runtime_state: string;
  /** alive | stopped | unverifiable | not_started */
  runtime_liveness: string;
  executor: {
    /** responsive | unresponsive | disconnected | unknown */
    state: string;
    since_ms: number | null;
    last_heartbeat_ms: number | null;
    instance_id: string | null;
    /** The runtime was started by an earlier Executor that is gone. */
    replaced_since_start?: boolean;
  };
  freshness: string;
  termination: { state: string; forced: boolean | null; ended_by: string | null };
  containment: { level: string; missing?: string[] };
  failure: { code: string; detail?: string | null; since_ms?: number | null } | null;
  actions: Record<'stop' | 'send_message' | 'answer_permission', { available: boolean; reason: string | null }> & {
    /** E04.03: take the instruction out of the queue. */
    cancel_queue?: { available: boolean; reason: string | null };
  };
}

/** E04.03: where an instruction stands. */
export interface ServerQueue {
  entry_id: string;
  attempt_id: string;
  /** WAITING | DISPATCHED | CANCELLED */
  state: string;
  /** Among everything that waits on this server; null = it does not wait. */
  position: number | null;
  priority: number;
  enqueued_ms: number;
  decided_ms: number | null;
  /** The first of `reasons`; null = not looked at yet. */
  reason: string | null;
  reasons: { code: string }[];
}

/** E04.04: the right to write into the workspace, held by one attempt at a time. */
export interface ServerWorkspaceReservation {
  attempt_id: string;
  /** held | released */
  state: string;
  generation: number;
  acquired_ms: number;
  released_ms: number | null;
}

interface ServerAmounts {
  cpu_milli: number;
  memory_bytes: number;
  pids: number;
}
type Measured<T> = { [K in keyof T]: T[K] | null };

/** E04.05: what the last attempt was given, and what it uses. null = not known. */
export interface ServerAttemptResources {
  reservation: {
    /** none | held | released | released_without_end | not_recorded */
    state: string;
    amounts: ServerAmounts | null;
    policy_revision: string | null;
    executor_instance_id: string | null;
  };
  /** fresh | stale | unknown | final */
  freshness: string;
  usage:
    | (Partial<Measured<ServerAmounts>> & {
        /** cgroup | proc; null = it could not be measured. */
        source: string | null;
        measured_ms: number;
        limits?: ServerAmounts | null;
        limits_enforced?: boolean;
      })
    | null;
}

interface ServerCapacityLevel {
  host: number | null;
  limit: number | null;
  effective: number | null;
  used: number | null;
  available: number | null;
}

/** E04.05: room for executions on the server (`GET /resources`). */
export interface ServerResources {
  executor: string;
  measured_ms: number | null;
  /** fresh | stale | unknown */
  freshness: string;
  capacity: Record<'cpu_milli' | 'memory_bytes' | 'pids', ServerCapacityLevel> | null;
  /** Budgets and shares in the order CPU, memory, processes. */
  policy: { revision: string; budget: (number | null)[]; attempt: (number | null)[] } | null;
  enforcement: { state: string; missing: string[] } | null;
  containment: string | null;
  /** The caller's own; `elsewhere` only says that other work holds a slot too. */
  slots: { limit: number | null; held: number; unresolved: number; elsewhere?: boolean };
  reserved: ServerAmounts;
  used_by_executions: Measured<ServerAmounts>;
  admission: { decision: string; reasons: { code: string }[] } | null;
  queue?: { waiting: number; paused: boolean };
}

export interface ServerSession {
  id: string;
  workspace_id: string;
  workspace_name: string;
  runtime: string;
  native_session_id: string | null;
  model: string | null;
  /** queued | starting | running | completed | failed | cancelled | cancel_unverified | unknown */
  status: string;
  title: string;
  created_ms: number;
  last_activity_ms: number;
  event_cursor: number;
  attempts?: ServerAttempt[];
  attempt_count?: number;
  latest_phase?: string | null;
  /** E05: only summaries (the list and the stream) carry these. */
  objective?: string | null;
  attempt?: ServerAttemptSummary | null;
  attention?: ServerAttentionMark[];
  recovery?: 'none' | 'needs_check';
  provider?: { status: string; holds: boolean } | null;
  registry_rev?: number;
  /** E05 batch 2.1: the number of the session in the order the account made them (list and stream). */
  ordinal?: number;
  freshness?: string;
  connection_state?: string;
  last_observed_ms?: number | null;
  profile?: { principal: string; revision: number } | null;
  replayed?: boolean;
  pending_permissions?: ServerPermission[];
  work_context?: ServerWorkContext | null;
  acceptance?: ServerAcceptance;
  lifecycle?: ServerLifecycle | null;
  /** E04.06: the latest command of this session, from the command ledger. */
  command?: { type: string; state: string; attempt_id: string | null; target: string | null } | null;
  /** Summaries only: where the latest attempt's resource reservation stands. */
  reservation?: string | null;
  resources?: ServerAttemptResources | null;
  queue?: ServerQueue | null;
  workspace_reservation?: ServerWorkspaceReservation | null;
  /** E05.03: the kind of work the events of the runtime last showed; never a command or a file. */
  activity?: { kind: string; since_ms: number; ended_ms: number | null } | null;
}

export interface ServerAttemptSummary {
  attempt_id: string;
  attempt_no: number;
  phase: string;
  terminal: boolean;
  executor_session_id: string | null;
  started_ms?: number;
  /** E05 batch 3.1: the beginning of the latest instruction, for the list of sessions. */
  prompt?: string;
}

export interface ServerAttentionMark {
  id: string;
  kind: ServerAttentionItem['kind'];
  state: ServerAttentionItem['state'];
}

/** E05: counted by the server over all of the caller's sessions, whatever is loaded. */
export interface ServerCounts {
  total: number;
  working: number;
  queued: number;
  disturbed: number;
  needs_you: number;
  needs_you_sessions: number;
}

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  /** Why there was no room, when that is what the answer is about. */
  readonly reason: string | null;
  /** A logout not yet stored: whether the server keeps it through a restart; null = not said. */
  readonly held: boolean | null;
  constructor(status: number, code: string, message: string, reason: string | null = null, held: boolean | null = null) {
    super(message);
    this.held = held;
    this.status = status;
    this.code = code;
    this.reason = reason;
  }
}

export function isAuthError(status: number): boolean {
  return status === 401;
}

/** Only the server saying so ends a login; being out of reach keeps what is on screen. */
export function authAfterFailedCheck(
  previous: 'loading' | 'authed' | 'anon' | 'error',
  status: number | null,
  code?: string,
): 'authed' | 'anon' | 'error' {
  // A revoked account is refused with 403: that login is over too.
  if (status !== null && (isAuthError(status) || (status === 403 && code === 'REVOKED'))) return 'anon';
  return previous === 'authed' ? 'authed' : 'error';
}

export function errorCodeOf(body: unknown): string {
  if (body && typeof body === 'object') {
    const record = body as Record<string, unknown>;
    if (typeof record.error_code === 'string') return record.error_code;
    if (typeof record.error === 'string') return record.error;
  }
  return 'UNKNOWN';
}

/** The account whose data the page shows, and how many times that has been let go of. */
let shown: string | null = null;
let generation = 0;
let identityLost: (() => void) | null = null;

export function showIdentity(principal: string): void {
  shown = principal;
}

export function shownIdentity(): string | null {
  return shown;
}

/** From here on, no answer to an earlier request is applied. */
export function endIdentity(): void {
  shown = null;
  generation += 1;
}

/** Told when the server says that the account on the screen is not signed in here any more. */
export function onIdentityLost(listener: (() => void) | null): void {
  identityLost = listener;
}

/** A request about the login that gets no answer is given up, so that it can be repeated. */
const LOGIN_TIMEOUT_MS = 15_000;

let turn: Promise<unknown> = Promise.resolve();

/**
 * Signing in and out change the one cookie of the browser, so they go one after another: the answer
 * of a logout must not arrive after a newer login. Across tabs where the browser has locks.
 */
function oneAtATime<T>(change: () => Promise<T>): Promise<T> {
  if (typeof navigator !== 'undefined' && navigator.locks) {
    return navigator.locks.request('ahq.auth', change) as Promise<T>;
  }
  const next = turn.then(change, change);
  turn = next.catch(() => {});
  return next;
}

/** These ask about the login itself; their callers read the answer. */
const ABOUT_THE_LOGIN = ['/me', '/auth/login', '/auth/logout'];

async function request<T>(
  method: string,
  path: string,
  body?: unknown,
  /** The account the request is for, when the page has already let go of it. */
  principal: string | null = shown,
  /** Given up after this long, so that the caller can ask again. */
  timeoutMs?: number,
): Promise<T> {
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
  };
  if (method !== 'GET') {
    headers['x-ahq-csrf'] = '1';
  }
  // The cookie is shared by all tabs: the server refuses it if it is another account's by now.
  if (principal !== null) headers['x-ahq-principal'] = encodeURIComponent(principal);
  const asked = generation;
  // What they say about the login holds whatever the page showed when it asked.
  const aboutTheCookie = path === '/auth/login' || path === '/auth/logout';
  let response: Response;
  try {
    response = await fetch(`/api${path}`, {
      method,
      credentials: 'include',
      headers,
      ...(ABOUT_THE_LOGIN.includes(path) ? { signal: AbortSignal.timeout(LOGIN_TIMEOUT_MS) } : {}),
      ...(timeoutMs ? { signal: AbortSignal.timeout(timeoutMs) } : {}),
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch (err) {
    throw new ApiError(
      0,
      'NETWORK_ERROR',
      err instanceof Error ? err.message : 'network failure',
    );
  }
  const text = await response.text().catch((err) => {
    throw new ApiError(0, 'NETWORK_ERROR', err instanceof Error ? err.message : 'network failure');
  });
  if (asked !== generation && !aboutTheCookie) {
    throw new ApiError(0, 'STALE_IDENTITY', 'answer for an earlier login');
  }
  let parsed: unknown = null;
  try {
    parsed = text ? JSON.parse(text) : null;
  } catch {
    parsed = null;
  }
  if (!response.ok) {
    const code = errorCodeOf(parsed);
    const message =
      parsed && typeof parsed === 'object' && 'error' in (parsed as object)
        ? String((parsed as { error: unknown }).error)
        : `HTTP ${response.status}`;
    const reason = (parsed as { reason?: unknown } | null)?.reason;
    const gone = response.status === 401 || code === 'IDENTITY_CHANGED' || code === 'REVOKED';
    if (gone && shown !== null && !ABOUT_THE_LOGIN.includes(path)) identityLost?.();
    const held = (parsed as { held?: unknown } | null)?.held;
    throw new ApiError(
      response.status,
      code,
      message,
      typeof reason === 'string' ? reason : null,
      typeof held === 'boolean' ? held : null,
    );
  }
  return parsed as T;
}

export interface QuotaImpact {
  model: string;
  /** The caller's own sessions whose queued work waits for the model. */
  sessions: number;
}

export const api = {
  /** E05 batch 5.3: the records of the terminal of an attempt after a cursor (read only). */
  terminal(sessionId: string, attemptId: string, after: number): Promise<unknown> {
    return request<unknown>(
      'GET',
      `/sessions/${encodeURIComponent(sessionId)}/attempts/${encodeURIComponent(attemptId)}/terminal?after=${after}`,
      undefined,
      shown,
      15_000,
    );
  },
  health(): Promise<HealthInfo> {
    return request<HealthInfo>('GET', '/healthz');
  },
  me(): Promise<MeInfo> {
    return request<MeInfo>('GET', '/me');
  },
  /** `done` runs before anything that waits for its turn, so that nothing ends the new login. */
  login(principal: string, password: string, done?: () => void): Promise<{ principal: string; expires_ms: number }> {
    return oneAtATime(async () => {
      const answer = await request<{ principal: string; expires_ms: number }>('POST', '/auth/login', { principal, password });
      done?.();
      return answer;
    });
  },
  /** `wanted` is asked when its turn comes; null = it was not sent. */
  logout(principal: string | null = shown, wanted?: () => boolean): Promise<{ logged_out: boolean } | null> {
    return oneAtATime(async () =>
      wanted && !wanted() ? null : request<{ logged_out: boolean }>('POST', '/auth/logout', undefined, principal),
    );
  },
  /**
   * Whether the server still says that this login's logout is not confirmed, and if so `act`. No
   * sign-in comes in between: what is acted on is not a newer login.
   */
  ifStillEnded(act: () => void): Promise<boolean> {
    return oneAtATime(async () => {
      const ended = await request('GET', '/me').then(
        () => false,
        (err) => err instanceof ApiError && err.code === 'LOGOUT_UNCONFIRMED',
      );
      if (ended) act();
      return ended;
    });
  },
  workspaces(): Promise<{ workspaces: WorkspaceInfo[] }> {
    return request('GET', '/workspaces');
  },
  registerWorkspace(name: string): Promise<WorkspaceInfo> {
    return request('POST', '/workspaces', { name });
  },
  selectWorkspace(workspaceId: string): Promise<{ workspace_id: string; canonical_path: string }> {
    return request('PUT', '/me/workspace', { workspace_id: workspaceId });
  },
  agentProfile(): Promise<AgentProfileInfo> {
    return request<AgentProfileInfo>('GET', '/agent-profile');
  },
  resources(): Promise<ServerResources> {
    return request('GET', '/resources');
  },
  // --- E03 native sessions -------------------------------------------------
  sessions(page?: {
    limit: number;
    before?: string | null;
  }): Promise<{ sessions: ServerSession[]; next: string | null; counts: ServerCounts }> {
    const query = page
      ? `?limit=${page.limit}${page.before ? `&before=${encodeURIComponent(page.before)}` : ''}`
      : '';
    return request('GET', `/sessions${query}`);
  },
  session(id: string): Promise<ServerSession> {
    return request('GET', `/sessions/${encodeURIComponent(id)}`);
  },
  createSession(
    workspaceId: string,
    prompt: string,
    clientRequestId: string,
    task?: { scope?: string; acceptance?: string },
  ): Promise<ServerSession> {
    return request('POST', '/sessions', {
      workspace_id: workspaceId,
      prompt,
      client_request_id: clientRequestId,
      ...(task && (task.scope || task.acceptance) ? { task } : {}),
    });
  },
  /** `attemptId`: the latest attempt on the screen; the server refuses it when a later one exists. */
  sendMessage(id: string, prompt: string, clientRequestId: string, attemptId?: string | null): Promise<ServerSession> {
    return request('POST', `/sessions/${encodeURIComponent(id)}/messages`, {
      prompt,
      client_request_id: clientRequestId,
      ...(attemptId ? { attempt_id: attemptId } : {}),
    });
  },
  replyPermission(
    id: string,
    requestId: string,
    decision: 'once' | 'reject',
    attemptId?: string | null,
  ): Promise<ServerSession> {
    return request(
      'POST',
      `/sessions/${encodeURIComponent(id)}/permissions/${encodeURIComponent(requestId)}/reply`,
      { decision, ...(attemptId ? { attempt_id: attemptId } : {}) },
    );
  },
  attention(): Promise<{ items: ServerAttentionItem[]; counts: { active: number; unverified: number } }> {
    return request('GET', '/attention');
  },
  acknowledgeAttention(id: string): Promise<ServerAttentionItem> {
    return request('POST', `/attention/${encodeURIComponent(id)}/acknowledge`, {});
  },
  respondAttention(
    id: string,
    action: 'approve_once' | 'reject' | 'dismiss' | 'retry_now',
    /** For `retry_now`: the number of sessions the person was told it reaches. */
    affected?: number,
  ): Promise<ServerAttentionItem> {
    return request('POST', `/attention/${encodeURIComponent(id)}/respond`, { action, affected });
  },
  /** One item; an active quota item also says what lifting its hold reaches. */
  attentionItem(id: string): Promise<ServerAttentionItem & { impact?: QuotaImpact }> {
    return request('GET', `/attention/${encodeURIComponent(id)}`);
  },
  continuity(sessionId: string): Promise<ServerContinuity> {
    return request('GET', `/sessions/${encodeURIComponent(sessionId)}/continuity`);
  },
  recover(
    sessionId: string,
    action: string,
    attemptId: string,
    phase: string,
    seen?: string | null,
  ): Promise<ServerContinuity> {
    return request('POST', `/sessions/${encodeURIComponent(sessionId)}/recovery`, {
      action,
      attempt_id: attemptId,
      phase,
      ...(seen ? { seen } : {}),
    });
  },
  /** What became of a request this browser sent (E0403-R2). */
  findRequest(clientRequestId: string): Promise<{ found: boolean; session_id?: string }> {
    return request('GET', `/requests/${encodeURIComponent(clientRequestId)}`);
  },
  cancelSession(id: string, clientRequestId?: string, attemptId?: string | null): Promise<ServerSession> {
    return request(
      'POST',
      `/sessions/${encodeURIComponent(id)}/cancel`,
      {
        ...(clientRequestId ? { client_request_id: clientRequestId } : {}),
        ...(attemptId ? { attempt_id: attemptId } : {}),
      },
    );
  },
};

/** One thing that needs a human (E04.07). `actions` is empty when it cannot be answered now. */
export interface ServerAttentionItem {
  id: string;
  kind: 'permission' | 'recovery' | 'blocked' | 'resource' | 'failure' | 'quota';
  state: 'OPEN' | 'ACKNOWLEDGED' | 'UNVERIFIED' | 'RESOLVED' | 'REJECTED' | 'EXPIRED' | 'CANCELLED' | 'SUPERSEDED';
  reason: string;
  detail: { action?: string; resources?: string[] } | null;
  actions: string[];
  session_id: string;
  attempt_id: string;
  native_request_id: string | null;
  created_ms: number;
  resolved_ms: number | null;
  resolved_by: string | null;
  decision: string | null;
}

export interface StreamEventLike {
  event_id: string;
  stream_seq: number;
}

/**
 * Merge incoming stream events into the applied set: deduplicated by
 * event_id, ordered by stream_seq. Pure helper (unit-tested); the E02
 * slice itself renders no live session events (native streaming is E03).
 */
export function mergeEvents<T extends StreamEventLike>(
  existing: readonly T[],
  incoming: readonly T[],
): T[] {
  const byId = new Map<string, T>();
  for (const event of existing) byId.set(event.event_id, event);
  for (const event of incoming) byId.set(event.event_id, event);
  return [...byId.values()].sort(
    (a, b) => a.stream_seq - b.stream_seq || a.event_id.localeCompare(b.event_id),
  );
}
