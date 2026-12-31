import { ApiError } from './api';
import { reasonText } from './resources';

/** A request that was sent and whose outcome is not known. `parts` say what it was. */
export interface Unanswered {
  id: string;
  parts: unknown[];
  /** The latest attempt the sender had seen; it stays with the request (E05.07). */
  after?: string;
}

/** A kept value is the id, and after a space the attempt it was made after. */
function split(kept: string): { id: string; after?: string } {
  const [id, after] = kept.split(' ');
  return after ? { id, after } : { id };
}

/** Where unanswered requests are kept. */
export interface Store {
  load(): Record<string, string>;
  save(open: Record<string, string>): void;
}

interface Storage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

/** One list per account in the browser's storage. Without storage it lasts as long as the page. */
export function browserStore(principal: string, storage: Storage = window.localStorage): Store {
  const key = `ahq.unanswered.${principal}`;
  return {
    load() {
      try {
        const kept = JSON.parse(storage.getItem(key) ?? '{}');
        return kept && typeof kept === 'object' ? kept : {};
      } catch {
        return {};
      }
    },
    save(open) {
      try {
        if (Object.keys(open).length === 0) storage.removeItem(key);
        else storage.setItem(key, JSON.stringify(open));
      } catch {
        /* storage unavailable or full: the page still knows */
      }
    },
  };
}

/**
 * One id per command the user gives (E04.06). When the answer was lost (network failure, timeout,
 * server error, reload) the command may have been carried out, so giving the same command again must
 * use the same id: the server then returns the earlier result instead of doing it twice (E0403-R2).
 * "The same command" is only what is still unanswered; once answered, the same words are a new one.
 */
export class RequestIds {
  private open = new Map<string, string>();
  constructor(
    private readonly newId: () => string = () => crypto.randomUUID(),
    private store?: Store,
  ) {
    this.read();
  }

  /** Keep the unanswered requests in `store` from now on (who is signed in is known late). */
  use(store: Store): void {
    this.store = store;
    this.open = new Map();
    this.read();
  }

  /** Other tabs write to the same store, so it is read again before it is changed. */
  private read(): void {
    if (!this.store) return;
    for (const [command, id] of Object.entries(this.store.load())) this.open.set(command, id);
  }

  private change(command: string, id: string | null): void {
    const kept = this.store?.load();
    if (id === null) this.open.delete(command);
    else this.open.set(command, id);
    if (!this.store || !kept) return;
    if (id === null) delete kept[command];
    else kept[command] = id;
    this.store.save(kept);
  }

  unanswered(): Unanswered[] {
    const all = this.store ? Object.entries(this.store.load()) : [...this.open];
    return all.map(([command, kept]) => ({ ...split(kept), parts: JSON.parse(command) as unknown[] }));
  }

  /** An id this tab kept for itself, taken up again for the same command. */
  adopt(parts: unknown[], id: string, after?: string): void {
    const command = JSON.stringify(parts);
    if (this.store?.load()[command] ?? this.open.get(command)) return;
    this.change(command, after ? `${id} ${after}` : id);
  }

  /** The user gave up on it, or the server told what became of it. */
  forget(id: string): void {
    // Also what only this page still knows: another tab may have cleared the shared list.
    for (const [command, known] of this.open) if (split(known).id === id) this.change(command, null);
    const all = this.store ? Object.entries(this.store.load()) : [...this.open];
    for (const [command, known] of all) if (split(known).id === id) this.change(command, null);
  }

  /**
   * `parts` say what the command is: kind, target and content. `repeatable`: doing it again is safe
   * (a stop), so any answer from the server ends the command.
   */
  async run<T>(
    parts: unknown[],
    send: (requestId: string, after: string | null) => Promise<T>,
    repeatable = false,
    seen?: string | null,
  ): Promise<T> {
    const command = JSON.stringify(parts);
    const known = this.store?.load()[command] ?? this.open.get(command);
    const kept = known ?? (seen ? `${this.newId()} ${seen}` : this.newId());
    const { id, after } = split(kept);
    // Before it leaves: the page may be gone before the answer arrives.
    this.change(command, kept);
    try {
      const result = await send(id, after ?? null);
      this.change(command, null);
      return result;
    } catch (err) {
      // A 4xx is a definite answer; the next try is a new command. Unless it is not about the
      // command: an expired login or a busy server says nothing about an earlier try with this id.
      const answered = err instanceof ApiError && err.status >= 400;
      const definite = answered && err.status < 500 && !NOT_ABOUT_THE_COMMAND.has(err.status);
      if (answered && (repeatable || definite || NO_EFFECT.has(err.code))) {
        this.change(command, null);
      }
      throw err;
    }
  }
}

const NOT_ABOUT_THE_COMMAND = new Set([401, 403, 408, 429]);

/** Server errors that prove that nothing ran: the next try is a new command. */
const NO_EFFECT = new Set(['NOT_SPAWNED', 'WORKSPACE_NOT_FOUND', 'COMMAND_VOID', 'LEDGER_CHANGED', 'RUNTIME_BUSY', 'EXECUTOR_CLOSING', 'CAPACITY_INSUFFICIENT', 'POLICY_CHANGED', 'LIMIT_NOT_APPLIED']);

/** The server says by its code that the command changed nothing. */
export function provenNothingRan(err: unknown): boolean {
  return err instanceof ApiError && NO_EFFECT.has(err.code);
}

const TEXTS: Record<string, string> = {
  COMMAND_UNCERTAIN: 'Belum bisa dipastikan apakah perintah ini sudah dijalankan. Perintah tidak dikirim ulang otomatis.',
  STILL_PENDING: 'Keputusan belum sampai ke agen. Permintaan izin masih menunggu; kirim keputusan yang sama lagi.',
  PERMISSION_ALREADY_DECIDED: 'Permintaan izin ini sudah diputuskan. Keputusan pertama yang berlaku.',
  RUNTIME_BUSY: 'Sedang digunakan pekerjaan lain. Instruksi ini belum dijalankan; kirim lagi setelah pekerjaan itu selesai.',
  CAPACITY_INSUFFICIENT: 'Server tidak punya cukup ruang. Instruksi ini belum dijalankan; coba lagi nanti.',
  ATTEMPT_QUEUED: 'Instruksi sebelumnya masih mengantre. Tunggu gilirannya atau batalkan dulu.',
  POLICY_CHANGED: 'Kebijakan resource baru saja berubah. Instruksi ini belum dijalankan; kirim lagi.',
  LIMIT_NOT_APPLIED: 'Batas resource tidak dapat diterapkan, jadi instruksi ini tidak dijalankan.',
  RUNTIME_NOT_OWNED: 'Eksekusi ini dimulai oleh Executor sebelumnya. Executor sekarang tidak dapat menghentikannya.',
  EXECUTOR_CLOSING: 'Executor sedang dimatikan. Instruksi ini tidak dijalankan.',
  EXECUTOR_UNREACHABLE: 'Executor tidak dapat dihubungi. Perintah belum terkirim.',
  STALE_COMMAND: 'Perintah ini untuk instruksi sebelumnya, jadi tidak diterapkan.',
  PROBE_UNDER_WAY: 'Sudah ada instruksi percobaan untuk penyedia ini. Tunggu hasilnya.',
  NOTHING_WAITING: 'Tidak ada instruksi Anda yang menunggu model ini.',
  IMPACT_CHANGED: 'Jumlah sesi terdampak berubah. Baca lagi sebelum menyetujui.',
  ATTENTION_CLOSED: 'Permintaan ini sudah tidak berlaku. Tidak ada yang dikirim.',
  ATTENTION_UNVERIFIED: 'Belum dapat dipastikan runtime masih menunggu jawaban ini. Tidak ada yang dikirim.',
  ACTION_NOT_AVAILABLE: 'Tindakan ini tidak bisa dilakukan sekarang.',
  STOP_IN_PROGRESS: 'Penghentian sedang berjalan.',
};

/** No answer about the command: it may or may not have been carried out. */
export function answerLost(err: unknown): boolean {
  // Status 0: the request left or did not; no status arrived.
  return !(err instanceof ApiError) || err.status === 0 || err.status === 408 || err.status >= 500;
}

/** Whether it cannot be told what happened: no answer, or a server error that names nothing known. */
export function outcomeUnknown(err: unknown): boolean {
  return answerLost(err) && !(err instanceof ApiError && err.status >= 500 && err.code in TEXTS);
}

export function commandErrorText(err: unknown, fallback: string): string {
  if (err instanceof ApiError && ['RUNTIME_BUSY', 'CAPACITY_INSUFFICIENT'].includes(err.code)) {
    const why = reasonText(err.reason);
    if (why) return `${why} Instruksi ini belum dijalankan; coba lagi nanti.`;
  }
  if (err instanceof ApiError && TEXTS[err.code]) return TEXTS[err.code];
  return err instanceof Error ? err.message : fallback;
}
