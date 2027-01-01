// E05.07: what the control dock says about a session and which of the existing commands it offers.
// Pure. Only commands the server has are listed; whether one is taken is still the server's call.
import type { ServerSession } from './api';
import { queueText, waiting, workLabel } from './queue';

export type ControlKind =
  | 'queued' | 'blocked' | 'starting' | 'running' | 'permission' | 'stopping' | 'stop_unverified'
  | 'disconnected' | 'unknown' | 'completed' | 'failed' | 'cancelled' | 'quota' | 'idle';

export interface ControlState {
  kind: ControlKind;
  /** The attempt on the screen. Every command is for this one. */
  attemptId: string | null;
  phase: string | null;
  execution: string;
  connection: string;
  data: 'Terkini' | 'Lama';
  attention: string;
  stop: { label: string; disabled: string | null } | null;
  /** The earlier stop was not proven or not taken: pressing again is a new command. */
  again: boolean;
  cancelQueue: { disabled: string | null } | null;
  /** 'runtime' asks the Executor again (E04.09); 'reload' only reads the session again. */
  check: 'runtime' | 'reload' | null;
  /** The permission request whose decision is on its way. */
  deciding: string | null;
  /** Why nothing can be approved now; null = it can. */
  approveBlock: string | null;
  /** What this state means, when the conversation does not already say it. */
  note: string | null;
}

/** A command that was taken and has no result yet (command ledger). */
const UNDER_WAY = ['ACCEPTED', 'DISPATCHED', 'ACKNOWLEDGED'];
const STOPPING = ['stopping', 'force_stopping', 'verifying_stop'];

const NO_STOP: Record<string, string> = {
  NOT_STARTED: 'Proses belum dimulai, jadi belum ada yang dapat dihentikan.',
  STOP_IN_PROGRESS: 'Penghentian sedang berjalan.',
  RUNTIME_NOT_OWNED: 'Eksekusi ini dimulai oleh Executor sebelumnya, jadi tidak dapat dihentikan dari sini. Buka detail untuk pemulihan.',
  EXECUTOR_DISCONNECTED: 'Executor tidak terhubung, jadi perintah berhenti tidak dapat disampaikan.',
  EXECUTOR_UNRESPONSIVE: 'Executor tidak merespons, jadi perintah berhenti tidak dapat disampaikan.',
  ALREADY_ENDED: 'Eksekusi sudah berakhir.',
};

/**
 * A stop or a decision of this session has no result yet. Its result may change nothing else the
 * stream tells. Not an instruction: one that waits in the queue stays unsettled for as long as it waits.
 */
export function commandUnderWay(session: ServerSession | undefined): boolean {
  const command = session?.command;
  return Boolean(command && ['session.stop', 'session.permission'].includes(command.type) && UNDER_WAY.includes(command.state));
}

export function controlState(session: ServerSession): ControlState {
  const last = session.attempts?.at(-1);
  const latest = session.attempt ?? last ?? null;
  const phase = latest?.phase ?? session.latest_phase ?? null;
  const lifecycle = session.lifecycle;
  const executor = lifecycle?.executor.state;
  const lost = executor === 'disconnected' || executor === 'unresponsive';
  const command = session.command && UNDER_WAY.includes(session.command.state) && session.command.attempt_id === latest?.attempt_id ? session.command : null;
  const asks = (session.pending_permissions?.length ?? 0) > 0 || Boolean(session.attention?.some((i) => i.kind === 'permission' && i.state !== 'UNVERIFIED'));
  const has = (...kinds: string[]) => Boolean(session.attention?.some((i) => kinds.includes(i.kind)));
  const ended = Boolean(latest?.terminal);
  const queued = waiting(session) !== null || session.status === 'queued' || phase === 'QUEUED';

  let kind: ControlKind;
  if (queued) kind = has('blocked', 'resource', 'quota') ? 'blocked' : 'queued';
  else if (ended) kind = has('quota') ? 'quota' : session.status === 'failed' ? 'failed' : session.status === 'cancelled' ? 'cancelled' : session.status === 'completed' ? 'completed' : 'idle';
  else if (lost) kind = 'disconnected';
  else if (command?.type === 'session.stop' || STOPPING.includes(lifecycle?.runtime_state ?? '')) kind = 'stopping';
  else if (phase === 'CANCEL_UNVERIFIED' || session.status === 'cancel_unverified') kind = 'stop_unverified';
  else if (phase === 'UNKNOWN' || session.status === 'unknown') kind = 'unknown';
  else if (session.status === 'starting' || phase === 'REQUESTED') kind = 'starting';
  else if (session.status === 'running') kind = asks ? 'permission' : 'running';
  else kind = 'idle';

  const execution: Record<ControlKind, string> = {
    queued: 'Mengantre',
    blocked: workLabel(session),
    starting: 'Memulai',
    running: 'Berjalan',
    permission: 'Menunggu izin',
    stopping: 'Sedang dihentikan',
    stop_unverified: 'Penghentian belum terverifikasi',
    disconnected: 'Belum pasti, proses mungkin masih berjalan',
    unknown: 'Status belum pasti',
    completed: 'Selesai',
    failed: 'Gagal',
    cancelled: 'Dibatalkan',
    quota: 'Kuota habis',
    idle: workLabel(session),
  };

  const hasProcess = !queued && !ended && latest !== null;
  let stop: ControlState['stop'] = null;
  if (hasProcess) {
    const available = lifecycle?.actions.stop.available ?? true;
    const reason = lifecycle?.actions.stop.reason ?? '';
    stop = {
      label: kind === 'stop_unverified' ? 'Ulangi penghentian' : 'Hentikan',
      disabled:
        kind === 'stopping'
          ? NO_STOP.STOP_IN_PROGRESS
          : available
            ? null
            : (NO_STOP[reason] ?? 'Penghentian tidak tersedia pada keadaan ini.'),
    };
  }

  // F9: a command is for the instruction in the conversation; a later one is being read.
  const behind = last && session.attempt && session.attempt.attempt_id !== last.attempt_id && session.attempt.attempt_no > last.attempt_no;
  if (stop && behind) stop = { ...stop, disabled: 'Instruksi terbaru sedang dimuat. Tombol aktif setelah percakapan menampilkannya.' };
  const spent = session.command?.type === 'session.stop' && session.command.attempt_id === latest?.attempt_id && ['UNCERTAIN', 'REJECTED'].includes(session.command.state);

  const unsure = ['stopping', 'stop_unverified', 'disconnected', 'unknown', 'starting'].includes(kind);
  const notes: Partial<Record<ControlKind, string>> = {
    queued: waiting(session) ? queueText(waiting(session)!) : 'Belum ada proses yang dijalankan.',
    blocked: waiting(session) ? queueText(waiting(session)!) : 'Belum ada proses yang dijalankan.',
    disconnected: 'Koneksi terputus bukan berarti proses berhenti.',
  };

  return {
    kind,
    attemptId: latest?.attempt_id ?? null,
    phase,
    execution: execution[kind],
    connection: lost ? 'Executor terputus' : 'Tersambung',
    data: 'Terkini',
    attention: asks && hasProcess ? 'Menunggu izin Anda' : (session.attention?.length ?? 0) > 0 ? 'Perlu ditinjau' : 'Tidak ada',
    stop,
    again: kind === 'stop_unverified' || Boolean(spent),
    cancelQueue: queued ? { disabled: (session.lifecycle?.actions.cancel_queue?.available ?? true) ? null : 'Instruksi ini sudah mendapat giliran.' } : null,
    check: unsure ? (hasProcess ? 'runtime' : 'reload') : null,
    deciding: command?.type === 'session.permission' ? (command.target ?? null) : null,
    approveBlock: null,
    note: notes[kind] ?? null,
  };
}

/** The provider refused the latest instruction for a used-up allowance. */
export function quotaControl(c: ControlState): ControlState {
  return { ...c, kind: 'quota', execution: 'Kuota habis', note: 'Instruksi ini ditolak penyedia karena kuota habis.' };
}

const OLD = 'Data lama: sambungan browser ke server terputus.';

/**
 * Over a screen that stopped updating: nothing is current. Stopping and refusing stay possible, both
 * are tied to the attempt on the screen. Leaving the queue does not: the instruction may have started
 * since, and the same command would then end running work.
 */
export function staleControl(c: ControlState): ControlState {
  return {
    ...c,
    data: 'Lama',
    connection: 'Browser terputus',
    execution: `${c.execution} (terakhir diketahui)`,
    approveBlock: `${OLD} Izin baru dapat diberikan setelah tersambung lagi.`,
    check: 'reload',
    cancelQueue: c.cancelQueue && { disabled: `${OLD} Instruksi ini mungkin sudah berjalan; antrean dapat dibatalkan setelah tersambung lagi.` },
    note: `${OLD} Hentikan dan Tolak dikirim hanya bila server dapat memeriksa sasarannya.`,
  };
}
