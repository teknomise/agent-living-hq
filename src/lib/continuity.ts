/** Checkpoint and recovery of one session, as `GET /sessions/{id}/continuity` tells it. */

export interface WorkspaceChanges {
  status: string;
  changed_count: number;
  changes: { path: string; change: string; by: string }[];
  needs_review: boolean;
  digest?: string | null;
}

export interface ServerContinuity {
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
