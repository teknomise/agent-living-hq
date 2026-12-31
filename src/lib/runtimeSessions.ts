// Maps authoritative server records (+ the live stream of the running attempt) to the
// AgentSession shape the Living Workspace renders. No field is fabricated: transcript text,
// activities and identities come from the runtime/Executor; unknown stays "UNVERIFIED"/null.
import type {
  AgentSession,
  ConversationTimelineItem,
  RuntimeIdentity,
} from '../types/agentHq';
import type { ServerAttempt, ServerSession } from './api';
import type { LiveStreamState } from './liveStream';
import { parseOpenCodeOutput } from './opencodeEvents';
import { lifecycleText, lifecycleView } from './lifecycle';
import { agentName } from './agentIdentity';
import type { AgentProfileInfo } from './api';
import { queueRows, queueText, waiting, workLabel } from './queue';
import { resourceRows } from './resources';

export const UNVERIFIED = 'UNVERIFIED';

function clock(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
}

/** The text to render for one attempt: persisted transcript when terminal, live stream otherwise. */
export function attemptText(attempt: ServerAttempt, live: LiveStreamState | null): string {
  // R2A: an unverified stop is not terminal, but its stored transcript is still shown.
  if (attempt.terminal || attempt.phase === 'CANCEL_UNVERIFIED') return attempt.output ?? '';
  if (live && attempt.executor_session_id && live.executorSessionId === attempt.executor_session_id) {
    return live.text;
  }
  return '';
}

export function isRunning(session: ServerSession): boolean {
  // A summary names the latest attempt; a detail carries all of them.
  const last = session.attempt ?? session.attempts?.at(-1);
  // What waits in the queue has no process (E04.03).
  if (session.status === 'queued' || last?.phase === 'QUEUED') return false;
  // An unverified stop (R2A) is unresolved, but it is not a process HQ can show as running.
  if (last) return !last.terminal && last.phase !== 'CANCEL_UNVERIFIED';
  return session.status === 'starting' || session.status === 'running';
}

/** A permission the runtime waits for: from the detail, or from what the Attention Manager lists. */
export function asksPermission(session: ServerSession): boolean {
  if ((session.pending_permissions ?? []).length > 0) return true;
  return session.attention?.some((i) => i.kind === 'permission' && i.state !== 'UNVERIFIED') ?? false;
}

function statusFor(session: ServerSession): AgentSession['status'] {
  if (isRunning(session) && asksPermission(session)) return 'needs-you';
  // Whatever else asks for a human, as long as the state itself is known.
  if (session.status !== 'unknown' && (session.attention?.length ?? 0) > 0) return 'needs-you';
  switch (session.status) {
    case 'queued':
      return 'queued'; // accepted, nothing started
    case 'running':
      return 'live'; // Executor reported RUNNING for a live process tree
    case 'unknown':
      return 'disconnected'; // evidence missing: read-only, never "running"
    default:
      return 'idle'; // starting | completed | failed | cancelled | cancel_unverified
  }
}

export function runtimeIdentity(session: ServerSession): RuntimeIdentity {
  const attempts = session.attempts ?? [];
  const last = attempts[attempts.length - 1];
  const latest = session.attempt ?? last;
  const running = isRunning(session);
  const queued = waiting(session);
  return {
    hqSessionId: session.id,
    nativeSessionId: session.native_session_id,
    model: session.model,
    workspaceId: session.workspace_id,
    workspaceName: session.workspace_name,
    attemptCount: attempts.length || session.attempt_count || 0,
    latestAttemptId: latest?.attempt_id ?? null,
    latestExecutorSessionId: latest?.executor_session_id ?? null,
    latestPhase: latest?.phase ?? session.latest_phase ?? null,
    eventCursor: session.event_cursor,
    createdMs: session.created_ms,
    lastActivityMs: session.last_activity_ms,
    running,
    canFollowUp:
      !running &&
      Boolean(session.native_session_id) &&
      session.status !== 'unknown' &&
      attempts.length > 0 &&
      !last?.blocks_new_execution,
    workContext: session.work_context
      ? {
          objective: session.work_context.objective ?? '',
          scope: session.work_context.scope ?? '',
          acceptance: session.work_context.acceptance ?? '',
          revision: session.work_context.task_revision ?? null,
        }
      : null,
    evidence: last?.evidence
      ? {
          added: last.evidence.added.map((f) => ({ path: f.path, sha256: f.sha256 })),
          modified: last.evidence.modified.map((f) => ({ path: f.path, sha256: f.sha256 })),
          removed: last.evidence.removed,
          unchangedCount: last.evidence.unchanged_count,
        }
      : null,
    acceptanceLabel:
      session.acceptance?.status === 'NOT_ASSESSED' || !session.acceptance
        ? 'belum dinilai (menunggu manusia)'
        : session.acceptance.status,
    lifecycle: lifecycleView(session.lifecycle),
    queue: queued
      ? {
          position: queued.position,
          text: queueText(queued),
          canCancel: session.lifecycle?.actions.cancel_queue?.available ?? true,
        }
      : null,
    resources: [...queueRows(session.queue, session.workspace_reservation), ...resourceRows(session.resources)],
    pendingPermissions: running
      ? (session.pending_permissions ?? []).map((p) => ({
          id: p.id,
          action: p.action,
          resources: p.resources ?? [],
          patch: p.metadata?.files?.find((f) => typeof f.patch === 'string')?.patch ?? null,
          message: p.message ?? null,
        }))
      : [],
  };
}

function terminalNote(attempt: ServerAttempt): string | null {
  switch (attempt.phase) {
    case 'COMPLETED':
      return null;
    case 'FAILED':
      return `Eksekusi berakhir dengan kegagalan (exit ${attempt.exit?.code ?? '?'}).`;
    case 'CANCELLED':
      if (!attempt.executor_session_id) return 'Dibatalkan saat mengantre; tidak ada proses yang pernah dijalankan.';
      return 'Eksekusi dihentikan oleh pengguna; Executor memverifikasi proses bersih.';
    case 'CANCEL_UNVERIFIED':
      return '⚠️ Penghentian diminta, tetapi proses belum terverifikasi berhenti. Instruksi baru diblokir sampai penghentian terbukti.';
    case 'UNKNOWN':
      // R4: also a runtime that exited while something it started has not been proven stopped.
      return '⚠️ Keadaan eksekusi belum dapat dipastikan: prosesnya belum terbukti berhenti. Instruksi baru diblokir sampai ada bukti.';
    default:
      return null;
  }
}

/** Recorded by the server is not the same as sent: what waits, or was cancelled there, was never sent. */
function deliveryOf(attempt: ServerAttempt): 'delivered' | 'queued' | undefined {
  if (attempt.phase === 'QUEUED') return 'queued';
  if (attempt.phase === 'CANCELLED' && !attempt.executor_session_id) return undefined;
  return 'delivered';
}

export function toAgentSession(
  session: ServerSession,
  live: LiveStreamState | null,
  username: string,
  profile?: AgentProfileInfo | null,
): AgentSession {
  const name = agentName(session.ordinal, session.id.slice(4, 8).toUpperCase(), profile);
  const attempts = session.attempts ?? [];
  const timeline: ConversationTimelineItem[] = [];
  let tokensIn = 0;
  let tokensOut = 0;
  let lastText = '';
  for (const attempt of attempts) {
    timeline.push({
      id: `prompt-${attempt.attempt_id}`,
      kind: 'user_message',
      authorName: username,
      text: attempt.prompt,
      timestamp: clock(attempt.started_ms),
      deliveryStatus: deliveryOf(attempt),
    });
    const parsed = parseOpenCodeOutput(attemptText(attempt, live), {
      complete: attempt.terminal || attempt.phase === 'CANCEL_UNVERIFIED',
    });
    tokensIn += parsed.tokens.input;
    tokensOut += parsed.tokens.output;
    const body: string[] = [...parsed.texts];
    for (const e of parsed.errors) body.push(`⚠️ Runtime melaporkan galat: ${e}`);
    if (parsed.rawLines.length > 0) body.push('```\n' + parsed.rawLines.join('\n') + '\n```');
    const why = attempt === attempts[attempts.length - 1] ? lifecycleText(session.lifecycle) : null;
    const note = why ?? terminalNote(attempt);
    if (note) body.push(note);
    if (attempt.terminal && attempt.output_truncated) {
      body.push('ⓘ Transkrip tersimpan tidak lengkap (batas retensi/ukuran).');
    }
    if (body.length > 0 || parsed.activities.length > 0) {
      timeline.push({
        id: `agent-${attempt.attempt_id}`,
        kind: 'agent_message',
        authorName: name,
        text: body.join('\n\n'),
        activities: parsed.activities,
        timestamp: attempt.ended_ms ? clock(attempt.ended_ms) : undefined,
      });
    }
    if (body.length > 0) lastText = body[body.length - 1];
  }
  const running = isRunning(session);
  const ident = runtimeIdentity(session);
  const latest = attempts[attempts.length - 1];
  let workingLabel: string | undefined;
  if (ident.queue) {
    workingLabel = ident.queue.text;
  } else if (running) {
    workingLabel =
      ident.lifecycle?.problem
        ? ident.lifecycle.problem
        : ['stopping', 'force_stopping', 'verifying_stop'].includes(session.lifecycle?.runtime_state ?? '')
        ? `${ident.lifecycle?.runtime}…`
        : asksPermission(session)
        ? 'OpenCode menunggu keputusan izin Anda (kartu izin di bawah).'
        : session.status === 'running'
        ? 'OpenCode sedang mengeksekusi (proses aktif terverifikasi oleh Executor).'
        : session.status === 'unknown'
        ? 'Menunggu bukti dari Executor bahwa semua proses sudah berhenti…'
        : 'Menunggu bukti runtime pertama dari Executor…';
  }
  return {
    id: session.id,
    agentName: name,
    project: session.workspace_name,
    shortTag: session.id.slice(4, 8).toUpperCase(),
    roomId: 'development',
    runtimeProvider: 'opencode',
    runtime: ident,
    statusLabel: workLabel(session),
    status: statusFor(session),
    lastActivityAt: clock(session.last_activity_ms),
    lastActivitySummary: (lastText || session.objective || session.title).replace(/\s+/g, ' ').slice(0, 120),
    lastActivityEventMs: session.last_activity_ms,
    workingLabel,
    timeline,
    filesChanged: [],
    sessionMeta: {
      model: session.model ?? UNVERIFIED,
      branch: `workspace: ${session.workspace_name}`,
      uptime: latest ? clock(latest.started_ms) : '—',
      tokensUsed: tokensIn + tokensOut > 0 ? `${tokensIn} in / ${tokensOut} out` : '—',
      sandbox: '—',
    },
  };
}
