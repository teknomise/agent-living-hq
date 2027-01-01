import { useEffect, useRef, useState } from 'react';
import { api, type QuotaImpact } from '../lib/api';
import { commandErrorText } from '../lib/requestIds';

interface Props {
  requestId: string;
  onClose: () => void;
  /** Said after the answer, whatever it was: what is shown may be old now. */
  onDone: () => void;
  /** Releasing sends the instruction again: not on old data. */
  old?: boolean;
}

/**
 * Asked before an instruction is sent to a provider that refused. Nothing is lifted by hand: the
 * provider's answer to that one instruction decides.
 */
export function QuotaReleaseDialog({ requestId, onClose, onDone, old = false }: Props) {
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
        else setError('Penyedia ini sudah tidak ditahan.');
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
    if (!impact || old) return;
    setBusy(true);
    setError(null);
    try {
      await api.respondAttention(requestId, 'retry_now', impact.sessions);
      onDone();
      onClose();
    } catch (err) {
      setError(commandErrorText(err, 'Percobaan tidak dapat dikirim.'));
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
        Coba penyedia dengan satu instruksi?
      </h2>
      {impact ? (
        <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
          <dt className="text-hq-platinum/80">Model</dt>
          <dd className="break-all font-mono">{impact.model}</dd>
          <dt className="text-hq-platinum/80">Antrean Anda</dt>
          <dd data-affected>{impact.sessions} sesi Anda menunggu model ini</dd>
          <dt className="text-hq-platinum/80">Yang dikirim</dt>
          <dd>Satu instruksi Anda yang sudah mengantre, sebagai percobaan.</dd>
        </dl>
      ) : (
        !error && <p className="mt-3 text-xs">Membaca dampak…</p>
      )}
      {impact && (
        <p className="mt-3 text-xs">
          Tahanan berlaku per kredensial penyedia, yang bisa dipakai bersama akun lain. Bila penyedia menjawab, antrean
          untuk model ini dengan kredensial itu jalan lagi. Bila ditolak, tahanan tetap dan instruksi percobaan gagal. Penyedia dan model
          tidak diganti.
        </p>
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
          disabled={!impact || impact.sessions === 0 || busy || old}
          onClick={() => void release()}
          className="rounded border border-[var(--hq-gold-primary)] bg-[var(--hq-gold-primary)] px-3 py-1.5 text-xs font-bold text-black disabled:opacity-40"
        >
          Coba satu instruksi
        </button>
      </div>
    </dialog>
  );
}
