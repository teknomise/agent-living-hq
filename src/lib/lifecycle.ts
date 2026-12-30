// Words for the `lifecycle` object of the server (E04.02). Nothing is concluded here: an unknown
// value is shown as it came.
import type { ServerLifecycle } from './api';
import type { RuntimeIdentity } from '../types/agentHq';

const RUNTIME: Record<string, string> = {
  queued: 'Mengantre',
  not_started: 'Belum pernah berjalan',
  initializing: 'Menyiapkan runtime',
  starting: 'Memulai',
  running: 'Berjalan',
  waiting_permission: 'Menunggu keputusan izin',
  stopping: 'Menghentikan',
  force_stopping: 'Menghentikan paksa',
  verifying_stop: 'Memeriksa penghentian',
  unverified: 'Belum dapat dipastikan',
  ended: 'Berhenti',
};

const EXECUTOR: Record<string, string> = {
  responsive: 'Terhubung',
  unresponsive: 'Hidup, tetapi tidak merespons',
  disconnected: 'Tidak terhubung',
  unknown: 'Belum diperiksa',
};

const TERMINATION: Record<string, string> = {
  not_requested: 'Tidak diminta',
  in_progress: 'Sedang berlangsung',
  verified: 'Terbukti berhenti',
  unverified: 'Belum terbukti berhenti',
};

const CONTAINMENT: Record<string, string> = {
  VERIFIED: 'VERIFIED (batas kernel)',
  DEGRADED: 'DEGRADED (proses turunan dilacak, tanpa batas kernel)',
  UNVERIFIED: 'UNVERIFIED (penghentian tidak dapat dijamin)',
};

const PROBLEM: Record<string, string> = {
  EXECUTOR_DISCONNECTED: '⚠️ Executor tidak terhubung. Keadaan runtime tidak dapat diperiksa; ini tidak berarti pekerjaan selesai.',
  EXECUTOR_UNRESPONSIVE: '⚠️ Executor hidup tetapi tidak merespons. Keadaan runtime tidak dapat diperiksa; ini tidak berarti pekerjaan selesai.',
  EXECUTOR_REPLACED: '⚠️ Executor yang memulai eksekusi ini sudah tidak ada. Akhir prosesnya tidak dapat dibuktikan, jadi instruksi baru diblokir.',
  STOP_NOT_VERIFIED: '⚠️ Penghentian diminta, tetapi masih ada proses yang belum terbukti berhenti. Instruksi baru diblokir.',
  RUNTIME_END_UNVERIFIED: '⚠️ Runtime sudah berhenti, tetapi proses yang dijalankannya belum terbukti berhenti. Instruksi baru diblokir.',
  START_INTERRUPTED: '⚠️ Executor berhenti saat memulai runtime. Tidak dapat dipastikan apakah instruksi ini sempat berjalan.',
  LEDGER_NOT_COMPARABLE: '⚠️ Catatan Executor berubah. Tidak dapat dipastikan apakah instruksi ini sempat berjalan.',
};

const END: Record<string, string> = {
  RUNTIME_CRASHED: 'Runtime berhenti mendadak',
  RUNTIME_OUT_OF_MEMORY: 'Runtime dihentikan kernel karena melewati batas memori eksekusi',
  RUNTIME_ENDED_EARLY: 'Runtime berhenti sebelum memberi hasil',
  RUNTIME_REPORTED_FAILURE: 'Runtime melaporkan bahwa instruksi tidak berhasil',
  NEVER_STARTED: 'Runtime tidak pernah dijalankan',
  EXECUTOR_SHUTDOWN: 'Eksekusi dihentikan karena Executor dimatikan; proses terbukti bersih',
};

const word = (map: Record<string, string>, key: string) => map[key] ?? key;

/** What stands in the way of knowing or proving the state; null = nothing. */
export function lifecycleProblem(l: ServerLifecycle | null | undefined): string | null {
  return l?.failure ? (PROBLEM[l.failure.code] ?? null) : null;
}

/** One sentence for the conversation: the problem, or why the attempt ended. */
export function lifecycleText(l: ServerLifecycle | null | undefined): string | null {
  if (!l?.failure) return null;
  const end = END[l.failure.code];
  if (end) return l.failure.detail ? `${end} (${l.failure.detail}).` : `${end}.`;
  return lifecycleProblem(l);
}

export function lifecycleView(l: ServerLifecycle | null | undefined): RuntimeIdentity['lifecycle'] {
  if (!l) return null;
  const termination = word(TERMINATION, l.termination.state);
  return {
    runtime: word(RUNTIME, l.runtime_state),
    executor: word(EXECUTOR, l.executor.state),
    heartbeatMs: l.executor.last_heartbeat_ms,
    termination: l.termination.forced ? `${termination} (paksa)` : termination,
    containment: word(CONTAINMENT, l.containment.level),
    problem: lifecycleProblem(l),
    canStop: l.actions.stop.available,
  };
}
