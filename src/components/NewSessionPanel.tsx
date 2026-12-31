import { useEffect, useState } from 'react';
import { capacityView } from '../lib/resources';
import { useCapacity } from '../lib/useCapacity';

interface NewSessionPanelProps {
  /** Name of the registered workspace the session will run in (null => none selected). */
  workspaceName: string | null;
  busy: boolean;
  error: string | null;
  onCreate: (prompt: string, task?: { scope?: string; acceptance?: string }) => void;
  onCancel?: () => void;
  /** The form holds other words than before: it was opened, or typed in. */
  onEdit: () => void;
}

/**
 * Start a native OpenCode session. The browser sends ONLY the registered workspace id (chosen in
 * the workspace selector) and the instruction text; the server resolves the directory.
 */
export function NewSessionPanel({ workspaceName, busy, error, onCreate, onCancel, onEdit }: NewSessionPanelProps) {
  const [prompt, setPrompt] = useState('');
  const [scope, setScope] = useState('');
  const [acceptance, setAcceptance] = useState('');
  useEffect(() => onEdit(), []);
  const room = useCapacity();
  const capacity = room && capacityView(room);
  const canStart = Boolean(workspaceName) && prompt.trim().length > 0 && !busy;
  return (
    <div className="flex-1 min-h-0 flex items-center justify-center p-6 bg-hq-deep">
      <form
        aria-label="Sesi baru"
        className="w-full max-w-2xl space-y-3 rounded-xl border border-hq-gunmetal/65 hq-surface-recessed p-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (canStart) onCreate(prompt.trim(), { scope: scope.trim(), acceptance: acceptance.trim() });
        }}
      >
        <div className="space-y-1">
          <h2 className="font-display text-[14px] font-bold text-hq-platinum">Sesi kerja OpenCode</h2>
          <p className="text-[12px] text-hq-muted">
            {workspaceName
              ? `Dijalankan oleh Executor di workspace terdaftar “${workspaceName}”. Model: bawaan OpenCode (tanpa override).`
              : 'Pilih workspace terdaftar di bilah atas sebelum memulai sesi.'}
          </p>
          {capacity && (
            <p aria-label="Kapasitas server" className="text-[11px] text-hq-muted">
              {capacity.summary}
              {capacity.blocked && <span className="block text-hq-platinum">⚠️ {capacity.blocked}</span>}
            </p>
          )}
        </div>
        <textarea
          aria-label="Instruksi pekerjaan"
          rows={4}
          value={prompt}
          onChange={(e) => {
            onEdit();
            setPrompt(e.target.value);
          }}
          placeholder="Tulis instruksi pekerjaan untuk OpenCode…"
          className="w-full resize-y rounded border border-hq-gunmetal/70 bg-transparent px-3 py-2 text-[13px] text-hq-platinum focus:outline-none focus:border-hq-gold-warm"
        />
        <input
          aria-label="Lingkup pekerjaan (opsional)"
          value={scope}
          onChange={(e) => {
            onEdit();
            setScope(e.target.value);
          }}
          placeholder="Lingkup / di luar lingkup (opsional)"
          className="w-full rounded border border-hq-gunmetal/70 bg-transparent px-3 py-1.5 text-[12px] text-hq-platinum focus:outline-none focus:border-hq-gold-warm"
        />
        <input
          aria-label="Kriteria selesai (opsional)"
          value={acceptance}
          onChange={(e) => {
            onEdit();
            setAcceptance(e.target.value);
          }}
          placeholder="Kriteria selesai (opsional)"
          className="w-full rounded border border-hq-gunmetal/70 bg-transparent px-3 py-1.5 text-[12px] text-hq-platinum focus:outline-none focus:border-hq-gold-warm"
        />
        {error && (
          <p role="alert" className="text-[12px] text-red-300">
            {error}
          </p>
        )}
        <div className="flex items-center justify-end gap-2">
          {onCancel && (
            <button
              type="button"
              onClick={onCancel}
              className="px-3 py-1.5 rounded border border-hq-gunmetal/70 text-[12px] text-hq-platinum hover:bg-hq-steel"
            >
              Batal
            </button>
          )}
          <button
            type="submit"
            disabled={!canStart}
            className="px-3 py-1.5 rounded border border-hq-gold-warm/70 bg-hq-gold-primary/20 text-[12px] font-semibold text-hq-platinum hover:bg-hq-gold-primary/30 disabled:opacity-50"
          >
            {busy ? 'Memulai…' : 'Mulai sesi'}
          </button>
        </div>
      </form>
    </div>
  );
}
