// Maps authoritative server records (+ the live stream of the running attempt) to the
// AgentSession shape the Living Workspace renders. No field is fabricated: transcript text,
// activities and identities come from the runtime/Executor; unknown stays "UNVERIFIED"/null.
import type {
  AgentSession,
  ConversationTimelineItem,
  RuntimeIdentity,
  ToolActivity,
  TurnNotice,
} from '../types/agentHq';
import type { ServerAttempt, ServerPermission, ServerSession } from './api';
import type { LiveStreamState } from './liveStream';
import { parseOpenCodeOutput } from './opencodeEvents';
import { controlState, quotaControl, staleControl } from './controls';
import { lifecycleText, lifecycleView } from './lifecycle';
import { agentName } from './agentIdentity';
import type { AgentProfileInfo } from './api';
import { queueRows, queueText, waiting, workLabel } from './queue';
import { resourceRows } from './resources';

export const UNVERIFIED = 'UNVERIFIED';

/** The time of day; with the date when it was not today. */
function clock(ms: number): string {
  const at = new Date(ms);
  const time = at.toLocaleTimeString('id-ID', { hour: '2-digit', minute: '2-digit' });
  if (at.toDateString() === new Date().toDateString()) return time;
  return `${at.toLocaleDateString('id-ID', { day: 'numeric', month: 'short' })} ${time}`;
}

const ENDED: Record<string, string> = { COMPLETED: 'Selesai', FAILED: 'Gagal', CANCELLED: 'Dibatalkan' };

function turnEnd(attempt: ServerAttempt): string | undefined {
  const word = ENDED[attempt.phase];
  if (!word || !attempt.ended_ms) return undefined;
  const seconds = Math.round((attempt.ended_ms - attempt.started_ms) / 1000);
  const took = seconds < 60 ? `${seconds} dtk` : `${Math.floor(seconds / 60)} mnt ${seconds % 60} dtk`;
  return `${word} ${clock(attempt.ended_ms)} · ${took}`;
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

const PERMISSION_WAIT = 'Agen menunggu keputusan izin Anda. Jawab kartu izin di atas dulu.';

/** The reason the composer gives instead of a text box; null = an instruction can be sent. */
function sendBlock(session: ServerSession, running: boolean, canFollowUp: boolean): string | null {
  if (waiting(session)) {
    return 'Instruksi masih mengantre — instruksi berikutnya dapat dikirim setelah gilirannya selesai atau dibatalkan.';
  }
  const phase = session.attempt?.phase ?? session.attempts?.at(-1)?.phase;
  if (session.status === 'unknown' || phase === 'UNKNOWN') {
    return 'Keadaan eksekusi belum pasti. Instruksi baru diblokir sampai ada bukti prosesnya berhenti.';
  }
  if (session.status === 'cancel_unverified' || phase === 'CANCEL_UNVERIFIED') {
    return 'Instruksi baru diblokir sampai prosesnya terbukti berhenti.';
  }
  if (running) {
    if (asksPermission(session)) return PERMISSION_WAIT;
    if (['stopping', 'force_stopping', 'verifying_stop'].includes(session.lifecycle?.runtime_state ?? '')) {
      return 'Sedang menghentikan eksekusi. Instruksi berikutnya dapat dikirim setelah berhenti.';
    }
    return 'Eksekusi sedang berjalan — instruksi berikutnya dapat dikirim setelah selesai atau dihentikan.';
  }
  return canFollowUp ? null : 'Instruksi lanjutan belum tersedia: sesi native belum teramati dari runtime.';
}

/** A tool with no result only still runs while its attempt is known to run. */
function settle(activities: ToolActivity[], session: ServerSession, attempt: ServerAttempt, hole: boolean): ToolActivity[] {
  const open = (a: ToolActivity) => a.status === 'running' || a.status === 'pending';
  const executor = session.lifecycle?.executor?.state;
  const known = !(
    attempt.phase === 'UNKNOWN' ||
    (!attempt.terminal && (session.status === 'unknown' || executor === 'disconnected' || executor === 'unresponsive' || hole))
  );
  if (attempt.terminal || attempt.phase === 'CANCEL_UNVERIFIED') {
    return activities.map((a) => (open(a) ? { ...a, status: 'interrupted' } : a));
  }
  if (!known) return activities.map((a) => (open(a) ? { ...a, status: 'unknown' } : a));
  // Which tool asks is not said: with one open it is that one, with more none is called running.
  if (asksPermission(session)) {
    const status = activities.filter(open).length === 1 ? 'waiting' : 'pending';
    return activities.map((a) => (open(a) ? { ...a, status } : a));
  }
  return activities;
}

/** Why an attempt did not succeed: one notice, with the words of the runtime kept under it. */
function failureNotice(errors: string[], why: string | null, attempt: ServerAttempt, limited: boolean): TurnNotice | null {
  const limit = limited || errors.some((e) => /usage limit|quota|rate.?limit|insufficient.+(credit|balance)/i.test(e));
  const fallback = attempt.phase === 'FAILED' ? 'error' : 'warn';
  const tone = attempt.phase === 'CANCELLED' ? 'info' : errors.length > 0 ? 'error' : fallback;
  const title = limit && attempt.phase === 'FAILED'
    ? 'Kuota model habis. Instruksi ini tidak selesai; coba lagi setelah kuota pulih atau pakai model lain.'
    : why ?? (errors.length > 0 ? 'Runtime melaporkan galat.' : null);
  return title ? { tone, title: title.replace(/^⚠️\s*/, '').replace(/\s*Instruksi baru diblokir[^.]*\./, ''), details: errors.length > 0 ? errors : undefined } : null;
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
  const canFollowUp =
    !running &&
    Boolean(session.native_session_id) &&
    session.status !== 'unknown' &&
    attempts.length > 0 &&
    !last?.blocks_new_execution;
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
    canFollowUp,
    sendBlock: sendBlock(session, running, canFollowUp),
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
    control: controlState(session),
    pendingPermissions: running
      ? (session.pending_permissions ?? []).map((p) => ({
          id: p.id,
          action: p.action,
          resources: p.resources ?? [],
          patch: patchOf(p),
          extra: extraOf(p),
          message: p.message ?? null,
        }))
      : [],
  };
}

/** Every file of the request with its change; a file without one is named as such. */
function patchOf(p: ServerPermission): string | null {
  const files = p.metadata?.files ?? [];
  const given = files.filter((f) => typeof f.patch === 'string' && f.patch);
  if (given.length === 0) return null;
  if (files.length === 1) return given[0].patch!;
  return files
    .map((f) => `── ${f.file ?? '(berkas tanpa nama)'}\n${typeof f.patch === 'string' && f.patch ? f.patch : '(isi perubahan tidak disertakan)'}`)
    .join('\n');
}

/** What the card would otherwise leave out. A value that only repeats the request is not shown twice. */
function extraOf(p: ServerPermission): string | null {
  const said = [...(p.resources ?? []), p.message];
  const rest = Object.entries(p.metadata ?? {}).filter(
    ([name, value]) => !(name === 'files' && patchOf(p)) && !(typeof value === 'string' && said.includes(value)),
  );
  return rest.length === 0 ? null : JSON.stringify(Object.fromEntries(rest), null, 2);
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
  let usedUp = false;
  for (const attempt of attempts) {
    timeline.push({
      id: `prompt-${attempt.attempt_id}`,
      kind: 'user_message',
      turn: attempt.attempt_no,
      authorName: username,
      text: attempt.prompt,
      timestamp: clock(attempt.started_ms),
      deliveryStatus: deliveryOf(attempt),
    });
    const ended = attempt.terminal || attempt.phase === 'CANCEL_UNVERIFIED';
    const parsed = parseOpenCodeOutput(attemptText(attempt, live), { complete: ended });
    tokensIn += parsed.tokens.input;
    tokensOut += parsed.tokens.output;
    const body: string[] = [...parsed.texts];
    if (parsed.rawLines.length > 0) body.push('```\n' + parsed.rawLines.join('\n') + '\n```');
    const latestOne = attempt === attempts[attempts.length - 1];
    const why = latestOne ? lifecycleText(session.lifecycle) : null;
    const notices: TurnNotice[] = [];
    const failure = failureNotice(parsed.errors, why ?? terminalNote(attempt), attempt, parsed.limited);
    if (latestOne && attempt.phase === 'FAILED' && parsed.limited) usedUp = true;
    if (parsed.denied) {
      // The user's own refusal (E05.07). Only an attempt that ended is said to have stopped, and
      // then the refusal is the whole reason.
      const stopped = attempt.terminal && attempt.phase !== 'COMPLETED';
      notices.push({
        tone: 'warn',
        title: stopped
          ? 'Izin ditolak. Tindakan itu tidak dijalankan dan instruksi ini berhenti.'
          : 'Izin ditolak. Tindakan itu tidak dijalankan.',
        details: attempt.terminal && parsed.errors.length > 0 ? parsed.errors : undefined,
      });
      if (failure && !attempt.terminal) notices.push(failure);
    } else if (failure) notices.push(failure);
    if (latestOne && !ended && live?.executorSessionId === attempt.executor_session_id && live?.missing) {
      notices.push({ tone: 'info', title: 'Sebagian jawaban belum bisa ditampilkan selama eksekusi berjalan. Lengkap setelah selesai.' });
    }
    if (attempt.terminal && attempt.output_truncated) {
      notices.push({ tone: 'info', title: 'Transkrip tersimpan tidak lengkap (batas retensi/ukuran).' });
    }
    const current = live?.executorSessionId === attempt.executor_session_id ? live : null;
    const activities = settle(parsed.activities, session, attempt, Boolean(current?.hole));
    const reachable = !['disconnected', 'unresponsive'].includes(session.lifecycle?.executor?.state ?? '');
    const streaming = !ended && reachable && attempt.phase !== 'UNKNOWN' && attempt.phase !== 'QUEUED' && session.status !== 'unknown';
    if (body.length > 0 || activities.length > 0 || notices.length > 0) {
      timeline.push({
        id: `agent-${attempt.attempt_id}`,
        kind: 'agent_message',
        authorName: name,
        text: body.join('\n\n'),
        activities,
        notices,
        streaming,
        footer: turnEnd(attempt),
        timestamp: attempt.ended_ms ? clock(attempt.ended_ms) : undefined,
      });
    }
    if (body.length > 0) lastText = body[body.length - 1];
    else if (notices.length > 0) lastText = notices[0].title;
    else lastText = `Anda: ${attempt.prompt}`;
  }
  // Not opened yet: the summary only tells what was last asked.
  if (attempts.length === 0 && session.attempt?.prompt) lastText = `Anda: ${session.attempt.prompt}`;
  const running = isRunning(session);
  const ident = runtimeIdentity(session);
  if (usedUp && !running && !ident.queue) ident.control = quotaControl(ident.control);
  const latest = attempts[attempts.length - 1];
  let workingLabel: string | undefined;
  if (ident.queue) {
    workingLabel = ident.queue.text;
  } else if (running && (session.status !== 'unknown' || lifecycleView(session.lifecycle)?.problem)) {
    workingLabel =
      ident.lifecycle?.problem
        ? ident.lifecycle.problem
        : ['stopping', 'force_stopping', 'verifying_stop'].includes(session.lifecycle?.runtime_state ?? '')
        ? `${ident.lifecycle?.runtime}…`
        : asksPermission(session)
        ? 'OpenCode menunggu keputusan izin Anda.'
        : session.status === 'running'
        ? 'OpenCode sedang mengeksekusi (proses aktif terverifikasi oleh Executor).'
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

/** What is shown over a list that stopped updating: nothing in it is claimed to still run. */
export function asStale(session: AgentSession): AgentSession {
  return {
    ...session,
    workingLabel: undefined,
    timeline: session.timeline.map((item) =>
      item.kind === 'agent_message'
        ? {
            ...item,
            streaming: false,
            activities: item.activities?.map((a) => (a.status === 'running' || a.status === 'pending' ? { ...a, status: 'unknown' as const } : a)),
          }
        : item,
    ),
    runtime: session.runtime && {
      ...session.runtime,
      control: staleControl(session.runtime.control),
      sendBlock: 'Data lama: sambungan ke server terputus. Instruksi dapat dikirim setelah tersambung lagi.',
    },
  };
}
