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
  if (!reason) return 'Antre';
  if (reason.startsWith('WORKSPACE_')) return 'Menunggu workspace';
  if (SLOT.has(reason)) return 'Menunggu slot eksekusi';
  if (RESOURCES.has(reason)) return 'Menunggu sumber daya';
  return 'Antre';
}

export function waiting(session: ServerSession): ServerQueue | null {
  return session.status === 'queued' && session.queue?.state === 'WAITING' ? session.queue : null;
}

const STOPPING = ['stopping', 'force_stopping', 'verifying_stop'];
const ENDED: Record<string, string> = { completed: 'Selesai', failed: 'Gagal', cancelled: 'Dibatalkan' };

/** What the session is doing, in the words of the status pill. An unknown value is shown as it came. */
export function workLabel(session: ServerSession): string {
  if (session.status === 'queued') return waitLabel(session.queue?.reason);
  if (session.status === 'unknown' || session.status === 'cancel_unverified') return 'Belum pasti';
  if (session.status === 'starting' || session.status === 'running') {
    if (STOPPING.includes(session.lifecycle?.runtime_state ?? '')) return 'Menghentikan';
    if (
      (session.pending_permissions ?? []).length > 0 ||
      session.attention?.some((i) => i.kind === 'permission')
    ) {
      return 'Menunggu izin';
    }
    return session.status === 'starting' ? 'Memulai' : 'Berjalan';
  }
  return ENDED[session.status] ?? session.status;
}

/** The server counts the caller's own waiting work only; what another account has there is not told. */
export const OWN_LINE = 'Posisi dalam antrean Anda';

/** One line for the user: where the work stands and what it waits for. */
export function queueText(q: ServerQueue): string {
  const where = q.position ? `Mengantre. ${OWN_LINE}: ${q.position}.` : 'Mengantre.';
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
    rows.push(q.position ? [OWN_LINE, String(q.position)] : ['Antrean', 'menunggu']);
    rows.push(['Mengantre sejak', new Date(q.enqueued_ms).toLocaleTimeString()]);
  } else if (q?.state === 'CANCELLED') {
    rows.push(['Antrean', 'dibatalkan']);
  }
  if (w) rows.push(['Hak tulis workspace', `${HOLD[w.state] ?? w.state} (#${w.generation})`]);
  return rows;
}
