// Words for resources as the server tells them (E04.05). A number that is not there is unknown: it is
// never shown as zero. A reservation is what was set aside, usage is what was measured.
import type { ServerAttemptResources, ServerResources } from './api';

const UNKNOWN = 'tidak diketahui';

const REASON: Record<string, string> = {
  EXECUTION_SLOT_EXHAUSTED: 'Sedang digunakan pekerjaan lain.',
  UNRESOLVED_EXECUTION: 'Ada eksekusi sebelumnya yang belum terbukti berhenti, jadi tempatnya belum dibebaskan.',
  MEMORY_CAPACITY_INSUFFICIENT: 'Memori yang boleh dipakai tidak cukup.',
  CPU_CAPACITY_INSUFFICIENT: 'Jatah CPU tidak cukup.',
  PID_CAPACITY_INSUFFICIENT: 'Jatah jumlah proses tidak cukup.',
  DISK_PRESSURE: 'Ruang disk hampir habis.',
  MEMORY_PRESSURE: 'Memori server sedang tertekan.',
  CONTAINMENT_UNVERIFIED: 'Penghentian proses tidak dapat dijamin di server ini.',
  LIMITS_NOT_ENFORCEABLE: 'Batas resource wajib, tetapi server ini belum dapat menerapkannya.',
  CAPACITY_UNKNOWN: 'Kapasitas server tidak dapat dibaca.',
  WORKSPACE_BUSY: 'Workspace ini sedang ditulis oleh sesi lain.',
  WORKSPACE_QUEUED: 'Ada instruksi lain yang lebih dulu mengantre untuk workspace ini.',
  WORKSPACE_UNRESOLVED: '⚠️ Eksekusi sebelumnya di workspace ini belum terbukti berhenti, jadi workspace belum dilepas.',
  WORKSPACE_UNAVAILABLE: '⚠️ Folder workspace tidak dapat dipakai.',
  EXECUTOR_UNAVAILABLE: 'Executor belum dapat dihubungi.',
  EXECUTOR_CLOSING: 'Executor sedang dimatikan.',
  MAINTENANCE: 'Antrean ditahan operator untuk pemeliharaan.',
  RUNTIME_BUSY: 'Executor masih memegang eksekusi lain. Akan dicoba lagi.',
  CAPACITY_INSUFFICIENT: 'Executor belum punya ruang. Akan dicoba lagi.',
  POLICY_CHANGED: 'Kebijakan resource baru berubah. Akan dicoba lagi.',
  LEDGER_CHANGED: 'Catatan Executor berganti. Akan dicoba lagi.',
  OWNER_REVOKED: '⚠️ Akses pemilik sesi ini dicabut.',
  PROVIDER_RATE_LIMITED: 'Menunggu batas penggunaan penyedia model dipulihkan.',
  PROVIDER_QUOTA_EXHAUSTED: 'Kuota penyedia model habis.',
  PROVIDER_AUTH_REQUIRED: '⚠️ Login ke penyedia model ditolak.',
  PROVIDER_UNAVAILABLE: 'Penyedia model sedang tidak tersedia. Akan dicoba lagi.',
};

export function reasonText(code: string | null | undefined): string | null {
  return code ? (REASON[code] ?? code) : null;
}

export function bytes(n: number | null | undefined): string {
  if (n === null || n === undefined) return UNKNOWN;
  const mib = n / 1048576;
  return mib >= 1024 ? `${(mib / 1024).toFixed(1)} GiB` : `${Math.round(mib)} MiB`;
}

export function cpu(milli: number | null | undefined): string {
  return milli === null || milli === undefined ? UNKNOWN : `${(milli / 1000).toFixed(2)} CPU`;
}

const RESERVATION: Record<string, string> = {
  none: 'belum ada',
  held: 'ditahan',
  released: 'dibebaskan',
  released_without_end: 'dibebaskan; akhir belum terbukti',
  not_recorded: 'tidak tercatat',
};

/** Rows for the session inspector: short, because it is narrow. */
export function resourceRows(r: ServerAttemptResources | null | undefined): [string, string][] {
  if (!r) return [];
  const u = r.usage?.source ? r.usage : null;
  const a = r.reservation.amounts;
  const rows: [string, string][] = [];
  if (u) {
    const when = new Date(u.measured_ms).toLocaleTimeString();
    rows.push(
      ['CPU dipakai', cpu(u.cpu_milli)],
      ['Memori dipakai', bytes(u.memory_bytes)],
      ['Proses/thread', u.pids === null || u.pids === undefined ? UNKNOWN : String(u.pids)],
      ['Terukur', r.freshness === 'final' ? `${when} (terakhir)` : r.freshness === 'stale' ? `⚠️ data lama, ${when}` : when],
    );
  } else {
    rows.push(['Pemakaian', 'belum terukur']);
  }
  if (a) rows.push(['Jatah', `${cpu(a.cpu_milli)} · ${bytes(a.memory_bytes)} · ${a.pids}`]);
  rows.push(['Reservasi', RESERVATION[r.reservation.state] ?? r.reservation.state]);
  if (r.usage?.limits) rows.push(['Batas kernel', r.usage.limits_enforced ? 'diterapkan' : '⚠️ belum diterapkan']);
  return rows;
}

/** One line on the room there is, and why a new session would wait (null = it would not). */
export function capacityView(r: ServerResources): { summary: string; blocked: string | null } {
  if (r.freshness === 'unknown' || !r.capacity) {
    return { summary: 'Kapasitas server belum diketahui.', blocked: null };
  }
  const slots = r.slots.limit === null ? `${r.slots.held}` : `${r.slots.held}/${r.slots.limit}`;
  const parts = [
    `Slot terpakai ${slots}`,
    ...(r.slots.elsewhere ? ['sebagian slot dipakai pekerjaan lain'] : []),
    `memori tersedia ${bytes(r.capacity.memory_bytes.available)} dari ${bytes(r.capacity.memory_bytes.effective)}`,
    `dicadangkan ${bytes(r.reserved.memory_bytes)} dari anggaran ${bytes(r.policy?.budget[1])}`,
    `dipakai agen ${bytes(r.used_by_executions.memory_bytes)}`,
    `containment ${r.containment ?? UNKNOWN}`,
    r.enforcement?.state === 'enforced' ? 'batas diterapkan kernel' : 'batas belum diterapkan kernel',
  ];
  const old = r.freshness === 'stale' ? '⚠️ Data lama: ' : '';
  return {
    summary: `${old}${parts.join(' · ')}.`,
    blocked:
      r.admission?.decision === 'refused'
        ? `${r.admission.reasons.map((x) => reasonText(x.code)).join(' ')} Sesi baru akan mengantre.`
        : null,
  };
}
