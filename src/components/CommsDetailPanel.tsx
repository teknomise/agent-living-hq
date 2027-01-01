// What is known about the open session, for reading beside the conversation. Ids and runtime
// internals are folded under "Detail teknis".
import { ChevronRight, X } from 'lucide-react';
import type { AgentSession } from '../types/agentHq';
import { ContinuityPanel } from './ContinuityPanel';

type Rows = [string, string][];

function List({ rows }: { rows: Rows }) {
  return (
    <dl className="rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 divide-y divide-hq-gunmetal/35">
      {rows.map(([name, value]) => (
        <div key={name} className="px-3 py-1.5 flex items-start justify-between gap-3 text-[12px]">
          <dt className="text-hq-muted shrink-0">{name}</dt>
          <dd className="font-mono text-hq-platinum text-right break-all">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

const heading = 'font-display text-[11px] font-semibold uppercase tracking-wider text-hq-muted';

export function CommsDetailPanel({ session, onClose }: { session: AgentSession; onClose: () => void }) {
  const runtime = session.runtime!;
  const files = runtime.evidence
    ? [
        ...runtime.evidence.added.map((f) => `baru: ${f.path}`),
        ...runtime.evidence.modified.map((f) => `diubah: ${f.path}`),
        ...runtime.evidence.removed.map((path) => `dihapus: ${path}`),
      ]
    : null;
  const lifecycle: Rows = runtime.lifecycle
    ? [
        ['Runtime', runtime.lifecycle.runtime],
        ['Executor', runtime.lifecycle.executor],
        ['Detak terakhir', runtime.lifecycle.heartbeatMs ? new Date(runtime.lifecycle.heartbeatMs).toLocaleTimeString('id-ID') : 'belum ada'],
        ['Penghentian', runtime.lifecycle.termination],
        ['Containment', runtime.lifecycle.containment],
      ]
    : [];
  return (
    <aside
      data-detail-panel
      aria-label="Detail sesi"
      className="absolute inset-y-0 right-0 z-30 w-full sm:w-[340px] xl:static xl:z-auto bg-[#0B1622] border-l border-hq-gunmetal/55 flex flex-col shrink-0 min-h-0 shadow-2xl xl:shadow-none"
    >
      <div className="px-3.5 py-2.5 border-b border-hq-gunmetal/45 hq-surface-header flex items-center justify-between gap-2 shrink-0">
        <h2 className="font-display text-[12.5px] font-bold uppercase tracking-[0.06em] text-hq-platinum">Detail sesi</h2>
        <button
          type="button"
          onClick={onClose}
          aria-label="Tutup detail sesi"
          className="p-1.5 rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel cursor-pointer"
        >
          <X className="w-4 h-4" />
        </button>
      </div>
      <div className="flex-1 min-h-0 overflow-y-auto p-3.5 space-y-4">
        <List
          rows={[
            ['Agen', session.agentName ?? '—'],
            ['Workspace', session.project],
            ['Status', session.statusLabel ?? session.status],
            ['Model', runtime.model ?? 'belum teramati (UNVERIFIED)'],
            ['Instruksi', String(runtime.attemptCount)],
            ['Aktivitas terakhir', session.lastActivityAt],
            ['Token', session.sessionMeta.tokensUsed],
            ['Penerimaan', runtime.acceptanceLabel],
          ]}
        />

        <section className="space-y-1.5">
          <h3 className={heading}>Perubahan berkas terukur</h3>
          {files && files.length > 0 ? (
            <ul className="rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 px-3 py-2 space-y-1 text-[11.5px] font-mono text-hq-platinum">
              {files.map((f) => (
                <li key={f} className="break-all">{f}</li>
              ))}
            </ul>
          ) : (
            <p className="text-[12px] text-hq-muted">{files ? 'Tidak ada perubahan terukur.' : 'Belum ada bukti perubahan.'}</p>
          )}
        </section>

        {runtime.workContext && (
          <section className="space-y-1.5">
            <h3 className={heading}>Tugas</h3>
            <p className="text-[12px] text-hq-platinum whitespace-pre-wrap break-words">{runtime.workContext.objective}</p>
          </section>
        )}

        <ContinuityPanel sessionId={session.id} old={session.runtime?.control.data === 'Lama'} />

        <details className="group">
          <summary className={`${heading} flex items-center gap-1 cursor-pointer select-none`}>
            <ChevronRight aria-hidden="true" className="w-3.5 h-3.5 group-open:rotate-90" />
            Detail teknis
          </summary>
          <div className="pt-2 space-y-2">
            <List
              rows={[
                ['ID sesi Agent HQ', runtime.hqSessionId],
                ['ID sesi native', runtime.nativeSessionId ?? 'belum teramati'],
                ['Attempt terakhir', runtime.latestAttemptId ?? '—'],
                ['Sesi Executor', runtime.latestExecutorSessionId ?? '—'],
                ['Fase Executor', runtime.latestPhase ?? '—'],
                ['Kursor event', String(runtime.eventCursor)],
                ['Provider', session.runtimeProvider],
                ...lifecycle,
                ...runtime.resources,
              ]}
            />
          </div>
        </details>
      </div>
    </aside>
  );
}
