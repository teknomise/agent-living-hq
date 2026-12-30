// Words for work that waits (E04.03) and for the workspace it needs (E04.04). Position and reason come
// from the server; nothing is guessed here.
import type { ServerQueue, ServerSession, ServerWorkspaceReservation } from './api';
import { reasonText } from './resources';

const SLOT = new Set(['EXECUTION_SLOT_EXHAUSTED', 'UNRESOLVED_EXECUTION']);
const RESOURCES = new Set([
  'CPU_CAPACITY_INSUFFICIENT',
  'MEMORY_CAPACITY_INSUFFICIENT',
  'PID_CAPACITY_INSUFFICIENT',
  'DISK_PRESSURE',
  'MEMORY_PRESSURE',
  'CAPACITY_UNKNOWN',
  'LIMITS_NOT_ENFORCEABLE',
  'CONTAINMENT_UNVERIFIED',
]);

/** Short name of what the work waits for. */
export function waitLabel(reason: string | null | undefined): string {
  if (!reason) return 'Queued';
  if (reason.startsWith('WORKSPACE_')) return 'Waiting for workspace';
  if (SLOT.has(reason)) return 'Waiting for execution slot';
  if (RESOURCES.has(reason)) return 'Waiting for resources';
  return 'Queued';
}

export function waiting(session: ServerSession): ServerQueue | null {
  return session.status === 'queued' && session.queue?.state === 'WAITING' ? session.queue : null;
}

const STOPPING = ['stopping', 'force_stopping', 'verifying_stop'];

/** What the session is doing, in the words of the status pill. An unknown value is shown as it came. */
export function workLabel(session: ServerSession): string {
  if (session.status === 'queued') return waitLabel(session.queue?.reason);
  if (session.status === 'unknown' || session.status === 'cancel_unverified') return 'Unknown';
  if (session.status === 'starting' || session.status === 'running') {
    if (STOPPING.includes(session.lifecycle?.runtime_state ?? '')) return 'Stopping';
    if (
      (session.pending_permissions ?? []).length > 0 ||
      session.attention?.some((i) => i.kind === 'permission')
    ) {
      return 'Needs attention';
    }
    return session.status === 'starting' ? 'Starting' : 'Running';
  }
  return session.status;
}

/** One line for the user: where the work stands and what it waits for. */
export function queueText(q: ServerQueue): string {
  const where = q.position ? `Mengantre di posisi ${q.position}.` : 'Mengantre.';
  const why = q.reasons.map((r) => reasonText(r.code)).filter(Boolean);
  const codes = q.reasons.map((r) => r.code);
  const next = codes.includes('PROVIDER_AUTH_REQUIRED')
    ? 'Perbarui login, lalu tekan Coba lagi di Needs You (perlu perhatian).'
    : codes.includes('PROVIDER_QUOTA_EXHAUSTED')
      ? 'Berjalan bila waktu pemulihan lewat. Tanpa waktu itu, tekan Coba lagi di Needs You (perlu perhatian).'
      : 'Berjalan sendiri saat gilirannya.';
  return [where, ...why, next].join(' ');
}

const HOLD: Record<string, string> = {
  held: 'dipegang sesi ini',
  released: 'sudah dilepas',
};

/** Rows for the session inspector. */
export function queueRows(
  q: ServerQueue | null | undefined,
  w: ServerWorkspaceReservation | null | undefined,
): [string, string][] {
  const rows: [string, string][] = [];
  if (q?.state === 'WAITING') {
    rows.push(['Antrean', q.position ? `posisi ${q.position}` : 'menunggu']);
    rows.push(['Mengantre sejak', new Date(q.enqueued_ms).toLocaleTimeString()]);
  } else if (q?.state === 'CANCELLED') {
    rows.push(['Antrean', 'dibatalkan']);
  }
  if (w) rows.push(['Hak tulis workspace', `${HOLD[w.state] ?? w.state} (#${w.generation})`]);
  return rows;
}
