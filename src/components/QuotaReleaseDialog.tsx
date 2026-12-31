import { useEffect, useRef, useState } from 'react';
import { api, type QuotaImpact } from '../lib/api';
import { commandErrorText } from '../lib/requestIds';

interface Props {
  requestId: string;
  onClose: () => void;
  /** Said after the answer, whatever it was: what is shown may be old now. */
  onDone: () => void;
}

/** Asked before a quota hold is lifted: it is on a model, so it may reach more than the session in view. */
export function QuotaReleaseDialog({ requestId, onClose, onDone }: Props) {
  const box = useRef<HTMLDialogElement>(null);
  const [impact, setImpact] = useState<QuotaImpact | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [round, setRound] = useState(0);

  useEffect(() => {
    box.current?.showModal();
  }, []);

  useEffect(() => {
    let gone = false;
    setImpact(null);
    api.attentionItem(requestId).then(
      (item) => {
        if (gone) return;
        if (item.impact) setImpact(item.impact);
        else setError('Tahanan ini sudah tidak aktif.');
      },
      (err) => {
        if (!gone) setError(commandErrorText(err, 'Dampak tindakan tidak dapat dibaca.'));
      },
    );
    return () => {
      gone = true;
    };
  }, [requestId, round]);

  const release = async () => {
    if (!impact) return;
    setBusy(true);
    setError(null);
    try {
      await api.respondAttention(requestId, 'retry_now', impact.sessions);
      onDone();
      onClose();
    } catch (err) {
      setError(commandErrorText(err, 'Tahanan tidak dapat dilepas.'));
      setRound((n) => n + 1);
      onDone();
    } finally {
      setBusy(false);
    }
  };

  return (
    <dialog
      ref={box}
      data-quota-release
      aria-labelledby="quota-release-title"
      onClose={onClose}
      className="m-auto w-[min(92vw,26rem)] rounded-md border border-[var(--hq-gunmetal)] bg-[var(--hq-elevated)] p-4 text-[var(--hq-platinum)] backdrop:bg-black/50"
    >
      <h2 id="quota-release-title" className="text-sm font-bold">
        Lepaskan tahanan penyedia?
      </h2>
      {impact ? (
        <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
          <dt className="text-hq-platinum/80">Model</dt>
          <dd className="break-all font-mono">{impact.model}</dd>
          <dt className="text-hq-platinum/80">Sesi terdampak</dt>
          <dd data-affected>{impact.sessions} sesi Anda yang mengantre</dd>
          <dt className="text-hq-platinum/80">Cakupan</dt>
          <dd>Semua pekerjaan yang memakai model ini, bukan hanya sesi yang sedang dibuka.</dd>
        </dl>
      ) : (
        !error && <p className="mt-3 text-xs">Membaca dampak…</p>
      )}
      {impact?.shared ? (
        <p data-shared className="mt-3 text-xs">
          Akun lain juga menunggu model ini. Melepas tahanan akan menjalankan pekerjaan mereka, jadi tindakan ini
          dinonaktifkan. Anda masih bisa membatalkan antrean Anda sendiri.
        </p>
      ) : (
        impact && (
          <p className="mt-3 text-xs">
            Belum ada bukti penyedia sudah bisa dipakai lagi, jadi instruksi bisa ditolak lagi. Instruksi yang sudah ditolak tidak
            dijalankan ulang. Penyedia dan model tidak diganti.
          </p>
        )
      )}
      {error && (
        <p role="alert" className="mt-3 text-xs font-semibold">
          {error}
        </p>
      )}
      <div className="mt-4 flex justify-end gap-2">
        <button
          type="button"
          onClick={onClose}
          className="rounded border border-[var(--hq-gunmetal)] px-3 py-1.5 text-xs font-semibold"
        >
          Batal
        </button>
        <button
          type="button"
          disabled={!impact || impact.shared || busy}
          onClick={() => void release()}
          className="rounded border border-[var(--hq-gold-primary)] bg-[var(--hq-gold-primary)] px-3 py-1.5 text-xs font-bold text-black disabled:opacity-40"
        >
          Lepaskan tahanan
        </button>
      </div>
    </dialog>
  );
}
