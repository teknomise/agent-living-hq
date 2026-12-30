/** Checkpoint and recovery of one session, as `GET /sessions/{id}/continuity` tells it. */

export interface WorkspaceChanges {
  status: string;
  changed_count: number;
  changes: { path: string; change: string; by: string }[];
  needs_review: boolean;
  digest?: string | null;
}

export interface ServerProvider {
  model: string | null;
  status: string;
  reason: string | null;
  observed_ms: number | null;
  /** Only a time the provider or the runtime named, or HQ's own pause; null = none. */
  retry_at_ms: number | null;
  /** Whether it still keeps work from being sent. */
  holds?: boolean;
  fresh: boolean;
  remaining: string;
}

const PROVIDER: Record<string, string> = {
  available: 'Penyedia menjawab pada pengamatan terakhir.',
  rate_limited: 'Kena batas penggunaan penyedia.',
  exhausted: 'Kuota penyedia habis.',
  temporarily_unavailable: 'Penyedia sedang tidak tersedia.',
  auth_required: 'Login ke penyedia ditolak.',
  unknown: 'Ketersediaan penyedia belum diketahui.',
};

/** What was observed about the provider, line by line. No number that was not reported. */
export function providerLines(p: ServerProvider): string[] {
  const time = (ms: number) => new Date(ms).toLocaleTimeString('id-ID', { hour: '2-digit', minute: '2-digit', timeZoneName: 'short' });
  const lines = [p.model ? `Model: ${p.model}` : 'Model: belum diketahui.', PROVIDER[p.status] ?? PROVIDER.unknown];
  if (p.reason) lines.push(`Kata runtime: ${p.reason}`);
  if (p.retry_at_ms) lines.push(`Percobaan berikutnya setelah pukul ${time(p.retry_at_ms)}.`);
  else if (p.holds === false && p.status !== 'available' && p.status !== 'unknown') lines.push('Waktu tunggu sudah lewat. Pekerjaan boleh dikirim lagi.');
  else if (p.status === 'exhausted') lines.push('Waktu pemulihan tidak diketahui.');
  if (p.observed_ms) lines.push(`Diamati pukul ${time(p.observed_ms)}${p.fresh ? '' : ' (pengamatan lama)'}.`);
  if (p.remaining === 'unsupported') lines.push('Sisa kuota tidak tersedia dari runtime.');
  return lines;
}

export interface ServerRuntime {
  version: string | null;
  reference: string;
  compatibility: string;
}

/** Which runtime answers, and whether Agent HQ was verified with it. */
export function runtimeLine(r: ServerRuntime): string {
  if (!r.version) return `Versi OpenCode belum diketahui (acuan ${r.reference}).`;
  if (r.compatibility === 'verified') return `OpenCode ${r.version}: terverifikasi.`;
  return `OpenCode ${r.version}: belum terverifikasi (acuan ${r.reference}).`;
}

export interface ServerContinuity {
  provider?: ServerProvider[];
  runtime?: ServerRuntime | null;
  session_id: string;
  attempt_id: string | null;
  phase: string | null;
  checkpoint: {
    revision: number;
    reason: string;
    created_ms: number;
    attempt_no: number;
    phase: string;
    context: { last_instruction?: string | null; remaining?: unknown };
  } | null;
  history: { revision: number; valid: boolean }[];
  workspace: WorkspaceChanges | null;
  continuity: { mode: string; note: string };
  conditions: { code: string; reason: string; evidence: string; impact: string }[];
  actions: string[];
  audit: { action: string; by: string; at_ms: number }[];
}

const REASONS: Record<string, string> = {
  accepted: 'Pekerjaan diterima',
  before_dispatch: 'Sebelum dikirim',
  context_changed: 'Konteks berubah',
  attention_requested: 'Menunggu manusia',
  instruction_completed: 'Instruksi selesai',
  execution_failed: 'Eksekusi gagal',
  execution_stopped: 'Eksekusi dihentikan',
  runtime_disturbed: 'Gangguan runtime',
  shutdown: 'Control Plane dimatikan',
  before_recovery: 'Sebelum pemulihan',
  workspace_reviewed: 'Workspace sudah diperiksa',
};

export const checkpointReason = (reason: string): string => REASONS[reason] ?? reason;

/** Actions that have their own place already (Stop button, composer) are not repeated here. */
const BUTTONS: Record<string, string> = {
  check_again: 'Periksa lagi',
  stop_leftovers: 'Hentikan proses sisa',
  review_workspace: 'Tandai sudah diperiksa',
  start_from_checkpoint: 'Mulai eksekusi baru dari checkpoint',
};

export const panelButtons = (view: ServerContinuity): { action: string; label: string }[] =>
  view.actions.filter((a) => a in BUTTONS).map((action) => ({ action, label: BUTTONS[action] }));

export function workspaceLine(w: WorkspaceChanges): string {
  switch (w.status) {
    case 'unchanged':
      return 'Tidak ada perubahan pada berkas yang diperiksa sejak checkpoint. Berkas titik, node_modules, target, __pycache__, dan symlink tidak diperiksa.';
    case 'agent':
      return `${w.changed_count} berkas berubah oleh pekerjaan agen.`;
    case 'external':
      return `${w.changed_count} berkas berubah di luar pekerjaan agen. Perlu diperiksa.`;
    case 'unavailable':
      return 'Workspace tidak tersedia.';
    default:
      return w.needs_review
        ? 'Tidak bisa dipastikan apa yang berubah. Perlu diperiksa.'
        : 'Tidak bisa dipastikan apa yang berubah.';
  }
}
