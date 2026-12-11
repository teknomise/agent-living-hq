import type { AgentSession } from '../types/agentHq';

/** Serialize a session transcript into a downloadable JSON payload. */
export function buildSessionTranscript(session: AgentSession): { filename: string; content: string } {
  const name = (session.agentName ?? 'session').toLowerCase();
  return {
    filename: `agent-hq-${name}-${session.id.slice(0, 8)}.json`,
    content: JSON.stringify(session, null, 2),
  };
}

export function downloadSessionTranscript(session: AgentSession): void {
  const { filename, content } = buildSessionTranscript(session);
  const blob = new Blob([content], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  URL.revokeObjectURL(url);
}
