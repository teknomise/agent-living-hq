// E05.03: who stands in the office and what they are shown doing. Only what the server said:
// no evidence of a tool means plain work, and old data moves nothing.
import type { AgentProfileInfo, ServerSession } from './api';
import { agentName } from './agentIdentity';
import { workLabel } from './queue';
import type { RoomId } from '../types/agentHq';

/** An ended session rests in the office this long, then it is only history. */
export const ARCHIVE_AFTER_MS = 10 * 60_000;

export type Activity =
  | 'starting' | 'working' | 'reading' | 'writing' | 'command' | 'test'
  | 'waiting_permission' | 'queued' | 'resource_blocked' | 'quota_blocked' | 'stopping'
  | 'completed' | 'failed' | 'cancelled' | 'disconnected' | 'unknown';

/** How the body is held. It shows no more than the activity says. */
export type Pose = 'type' | 'read' | 'watch' | 'sit' | 'raise' | 'wait' | 'rest' | 'trouble';

const POSE: Record<Activity, Pose> = {
  starting: 'sit', working: 'sit', reading: 'read', writing: 'type', command: 'type', test: 'watch',
  waiting_permission: 'raise', queued: 'wait', resource_blocked: 'wait', quota_blocked: 'wait', stopping: 'sit',
  completed: 'rest', cancelled: 'rest', failed: 'trouble', disconnected: 'trouble', unknown: 'trouble',
};

/** Animation only; never a source of state. */
export type Motion = 'work' | 'idle' | 'none';

export interface CharacterAttention {
  id: string;
  kind: string;
  /** It may no longer stand, so it cannot be answered. */
  unverified: boolean;
}

export interface Character {
  sessionId: string;
  name: string;
  tag: string;
  pose: Pose;
  runtime: string;
  model: string | null;
  workspace: string;
  objective: string;
  /** The status of the session in the words of the other modes. */
  status: string;
  activity: Activity;
  label: string;
  attention: CharacterAttention | null;
  connection: 'live' | 'stale' | 'disconnected';
  room: RoomId;
  motion: Motion;
  createdMs: number;
  lastActivityMs: number;
}

const LABEL: Record<Activity, string> = {
  starting: 'Memulai',
  working: 'Bekerja',
  reading: 'Membaca berkas',
  writing: 'Menulis berkas',
  command: 'Menjalankan perintah',
  test: 'Menjalankan uji',
  waiting_permission: 'Menunggu izin',
  queued: 'Mengantre',
  resource_blocked: 'Menunggu sumber daya',
  quota_blocked: 'Menunggu kuota penyedia',
  stopping: 'Menghentikan',
  completed: 'Selesai',
  failed: 'Gagal',
  cancelled: 'Dibatalkan',
  disconnected: 'Terputus dari Executor',
  unknown: 'Belum dapat dipastikan',
};

const TOOL = new Set<Activity>(['reading', 'writing', 'command', 'test', 'working']);
const ENDED = new Set(['completed', 'failed', 'cancelled']);
const STOPPING = new Set(['stopping', 'force_stopping', 'verifying_stop']);
const RESOURCE = /^(CPU|MEMORY|PID|DISK)_|CAPACITY|CONTAINMENT|LIMITS_NOT/;

/** The room of a kind of work. Nothing else puts an agent in a room. */
const WORK_ROOM: Partial<Record<Activity, RoomId>> = { reading: 'research', test: 'operations' };

function attentionOf(s: ServerSession): CharacterAttention | null {
  const marks = s.attention ?? [];
  const first = marks.find((m) => m.kind === 'permission') ?? marks[0];
  return first ? { id: first.id, kind: first.kind, unverified: first.state === 'UNVERIFIED' } : null;
}

function toolOf(s: ServerSession): { activity: Activity; recent: boolean } {
  const kind = s.activity?.kind as Activity | undefined;
  return {
    activity: kind && TOOL.has(kind) ? kind : 'working',
    recent: typeof s.activity?.ended_ms === 'number',
  };
}

function activityOf(s: ServerSession): { activity: Activity; recent: boolean } {
  const is = (activity: Activity) => ({ activity, recent: false });
  if (ENDED.has(s.status)) return is(s.status as Activity);
  if (s.status === 'queued') {
    const reason = s.queue?.reason ?? '';
    if (reason.startsWith('PROVIDER_')) return is('quota_blocked');
    return is(RESOURCE.test(reason) ? 'resource_blocked' : 'queued');
  }
  if (s.status !== 'starting' && s.status !== 'running') return is('unknown');
  const executor = s.lifecycle?.executor.state;
  if (executor === 'disconnected' || executor === 'unresponsive') return is('disconnected');
  // Not asked yet (after a restart of the server): nothing is known about now.
  if (executor && executor !== 'responsive') return is('unknown');
  const runtime = s.lifecycle?.runtime_state ?? '';
  if (STOPPING.has(runtime)) return is('stopping');
  if (runtime === 'unverified') return is('unknown');
  if (runtime === 'waiting_permission' || s.attention?.some((m) => m.kind === 'permission' && m.state !== 'UNVERIFIED')) {
    return is('waiting_permission');
  }
  if (s.status === 'starting' || runtime === 'initializing' || runtime === 'starting') return is('starting');
  return toolOf(s);
}

function roomOf(s: ServerSession, activity: Activity, asking: boolean): RoomId {
  switch (activity) {
    case 'queued':
    case 'resource_blocked':
    case 'quota_blocked':
      return 'waiting';
    case 'disconnected':
    case 'unknown':
      return 'command';
    case 'failed':
      return asking ? 'command' : 'pantry';
    case 'completed':
    case 'cancelled':
      return 'pantry';
    // It waits where the work it asks for is done.
    case 'waiting_permission':
      return WORK_ROOM[toolOf(s).activity] ?? 'development';
    default:
      return WORK_ROOM[activity] ?? 'development';
  }
}

function motionOf(activity: Activity): Motion {
  if (ENDED.has(activity) || activity === 'disconnected' || activity === 'unknown') return 'none';
  return TOOL.has(activity) || activity === 'starting' || activity === 'stopping' ? 'work' : 'idle';
}

/** One character for every session that is at work, waits, asks, or has just ended; oldest first. */
export function officeCharacters(
  sessions: ServerSession[],
  link: 'connecting' | 'live' | 'stale',
  now: number,
  profile?: AgentProfileInfo | null,
): Character[] {
  const present = sessions.filter(
    (s) => !ENDED.has(s.status) || (s.attention?.length ?? 0) > 0 || now - s.last_activity_ms < ARCHIVE_AFTER_MS,
  );
  const unique = [...new Map(present.map((s) => [s.id, s])).values()];
  unique.sort((a, b) => a.created_ms - b.created_ms || a.id.localeCompare(b.id));
  return unique.map((s) => {
    const { activity, recent } = activityOf(s);
    const attention = attentionOf(s);
    const stale = link !== 'live';
    const label = recent ? `Baru saja: ${LABEL[activity].toLowerCase()}` : LABEL[activity];
    return {
      sessionId: s.id,
      name: agentName(s.ordinal, s.id.slice(4, 8).toUpperCase(), profile),
      tag: s.id.slice(4, 8).toUpperCase(),
      pose: POSE[activity],
      runtime: s.runtime,
      model: s.model,
      workspace: s.workspace_name,
      objective: (s.objective ?? s.work_context?.objective ?? s.title).replace(/\s+/g, ' ').slice(0, 140),
      status: workLabel(s),
      activity,
      label: stale ? `Data lama · ${label.toLowerCase()}` : label,
      attention,
      connection: stale ? 'stale' : activity === 'disconnected' ? 'disconnected' : 'live',
      room: roomOf(s, activity, attention !== null),
      motion: stale ? 'none' : motionOf(activity),
      createdMs: s.created_ms,
      lastActivityMs: s.last_activity_ms,
    };
  });
}
