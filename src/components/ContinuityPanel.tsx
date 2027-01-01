import React, { useCallback, useEffect, useState } from 'react';
import { api } from '../lib/api';
import { commandErrorText } from '../lib/requestIds';
import { checkpointReason, panelButtons, providerLines, runtimeLine, workspaceLine, type ServerContinuity } from '../lib/continuity';

const box = 'p-3 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 text-[12px] space-y-1.5';
const heading = 'font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted';
const button =
  'rounded-md border border-hq-gunmetal/70 px-3 py-1.5 text-[12px] font-medium text-hq-platinum hover:bg-hq-steel disabled:opacity-50';

/** Where the work stands, what was last written down, and what can be done now (E04.08, E04.09). */
export function ContinuityPanel({ sessionId, old = false }: { sessionId: string; old?: boolean }) {
  const [view, setView] = useState<ServerContinuity | null>(null);
  const [problem, setProblem] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      setView(await api.continuity(sessionId));
      setProblem('');
    } catch (err) {
      // What is shown may be old; say so and offer nothing on it.
      setProblem(commandErrorText(err, 'tidak diketahui'));
    }
  }, [sessionId]);

  useEffect(() => {
    setView(null);
    void load();
    const timer = window.setInterval(() => void load(), 5000);
    return () => window.clearInterval(timer);
  }, [load]);

  const act = async (action: string) => {
    if (!view?.attempt_id || !view.phase) return;
    setBusy(true);
    try {
      setView(await api.recover(sessionId, action, view.attempt_id, view.phase, view.workspace?.digest));
      setProblem('');
    } catch (err) {
      const why = commandErrorText(err, 'tidak diketahui');
      await load();
      setProblem(why);
    } finally {
      setBusy(false);
    }
  };

  const checkpoint = view?.checkpoint;
  return (
    <div className="space-y-2" aria-label="Kontinuitas sesi">
      <div className={heading}>Checkpoint &amp; Pemulihan</div>
      {problem && (
        <div className={`${box} text-amber-400`} role="status">
          {problem}
        </div>
      )}
      {view && (
        <div className={box}>
          {checkpoint ? (
            <>
              <div className="text-hq-platinum">
                Revisi {checkpoint.revision} · {checkpointReason(checkpoint.reason)} ·{' '}
                {new Date(checkpoint.created_ms).toLocaleTimeString('id-ID')}
              </div>
              <div className="text-hq-muted break-words">
                Posisi: instruksi ke-{checkpoint.attempt_no} ({checkpoint.phase})
                {checkpoint.context.last_instruction ? ` — ${checkpoint.context.last_instruction}` : ''}
              </div>
              <div className="text-hq-muted">Pekerjaan tersisa: belum diketahui.</div>
            </>
          ) : (
            <div className="text-hq-muted">Belum ada checkpoint.</div>
          )}
          <div className="text-hq-platinum">{view.continuity.note}</div>
          {view.workspace && (
            <div className={view.workspace.needs_review ? 'text-amber-400' : 'text-hq-muted'}>
              Workspace: {workspaceLine(view.workspace)}
              {view.workspace.changes.slice(0, 5).map((c) => (
                <div key={c.path} className="font-mono text-[11px] truncate">
                  {c.change} {c.path}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
      {view?.runtime && (
        <div className="text-[11px] text-hq-muted" aria-label="Versi runtime">
          {runtimeLine(view.runtime)}
        </div>
      )}
      {view?.provider?.map((p) => (
        <div key={p.model ?? 'unknown'} className={box} aria-label="Penyedia model">
          {providerLines(p).map((line) => (
            <div key={line} className="text-hq-muted break-words">
              {line}
            </div>
          ))}
        </div>
      ))}
      {view?.conditions.map((c) => (
        <div key={c.code} className={`${box} border-amber-500/60`} data-condition={c.code}>
          <div className="text-amber-400 font-semibold">{c.reason}</div>
          <div className="text-hq-muted">{c.impact}</div>
          <div className="text-[11px] font-mono text-hq-muted">Sumber: {c.evidence}</div>
        </div>
      ))}
      {view && !problem && panelButtons(view).length > 0 && (
        <div className="flex flex-wrap gap-2">
          {/* On old data: looking again and stopping what is left, both checked by the server. */}
          {panelButtons(view).map((b) => (
            <button key={b.action} type="button" disabled={busy || (old && b.action !== 'check_again' && b.action !== 'stop_leftovers')} className={button} onClick={() => void act(b.action)}>
              {b.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
