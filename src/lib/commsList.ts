// Search and state filter of the session list of the Communication workspace.
import type { AgentSession } from '../types/agentHq';

export type SessionGroup = 'needs' | 'working' | 'queued' | 'done' | 'problem';

export const GROUP_LABEL: Record<SessionGroup, string> = {
  needs: 'Perlu Anda',
  working: 'Berjalan',
  queued: 'Antre',
  done: 'Berakhir',
  problem: 'Bermasalah',
};

/** `asking` = the open requests of the session. One session is in exactly one group. */
export function sessionGroup(session: AgentSession, asking: number): SessionGroup {
  if (asking > 0 || session.status === 'needs-you') return 'needs';
  const phase = session.runtime?.latestPhase;
  if (session.status === 'disconnected' || phase === 'FAILED' || phase === 'CANCEL_UNVERIFIED' || phase === 'UNKNOWN') return 'problem';
  if (session.status === 'queued') return 'queued';
  if (session.runtime?.running) return 'working';
  return 'done';
}

export function matchesSession(session: AgentSession, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [session.id, session.agentName, session.project, session.runtimeProvider, session.lastActivitySummary, session.statusLabel].some((v) =>
    v?.toLowerCase().includes(q),
  );
}
