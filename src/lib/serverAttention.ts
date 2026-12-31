// The server's attention items (E04.07) in the shape the workspace already renders.
import type { AttentionRequest, AttentionRequestType, RequestLifecycleStatus } from '../types/agentHq';
import type { ServerAttentionItem } from './api';

const TYPE: Record<ServerAttentionItem['kind'], AttentionRequestType> = {
  permission: 'permission_required',
  recovery: 'delivery_uncertain',
  blocked: 'execution_blocked',
  resource: 'execution_blocked',
  failure: 'execution_failed',
  quota: 'execution_blocked',
};

const TITLE: Record<ServerAttentionItem['kind'], string> = {
  permission: 'Permintaan izin',
  recovery: 'Keadaan belum pasti',
  blocked: 'Instruksi terhambat',
  resource: 'Server perlu tindakan',
  failure: 'Eksekusi gagal',
  quota: 'Penyedia model perlu tindakan',
};

function statusOf(i: ServerAttentionItem): RequestLifecycleStatus {
  switch (i.state) {
    case 'OPEN':
    case 'ACKNOWLEDGED':
      return 'pending';
    case 'UNVERIFIED':
      return 'unknown';
    case 'REJECTED':
      return 'rejected';
    case 'EXPIRED':
      return 'expired';
    case 'RESOLVED':
      return i.decision === 'once' ? 'approved' : 'resolved';
    default:
      return 'resolved'; // CANCELLED, SUPERSEDED: the note says which
  }
}

const NOTE: Partial<Record<ServerAttentionItem['state'], string>> = {
  ACKNOWLEDGED: 'Sudah dilihat, belum dijawab.',
  UNVERIFIED: '⚠️ Belum dapat dipastikan apakah permintaan ini masih berlaku, jadi belum bisa dijawab.',
  CANCELLED: 'Dibatalkan bersama eksekusinya.',
  SUPERSEDED: 'Digantikan instruksi yang lebih baru.',
  EXPIRED: 'Permintaan sudah tidak berlaku.',
};

function clock(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
}

export function toAttentionRequest(i: ServerAttentionItem, workspaceName: string, name = 'OpenCode'): AttentionRequest {
  const resources = i.detail?.resources?.join(', ');
  return {
    id: i.id,
    sessionId: i.session_id,
    roomId: 'development',
    agentLabel: `${name} · ${workspaceName}`,
    shortTag: i.session_id.slice(4, 8).toUpperCase(),
    type: TYPE[i.kind],
    title: TITLE[i.kind],
    description: resources ? `${i.reason} (${resources})` : i.reason,
    timestamp: clock(i.created_ms),
    status: statusOf(i),
    reason: i.reason,
    resolvedBy: i.resolved_by ?? undefined,
    resolvedAt: i.resolved_ms ? clock(i.resolved_ms) : undefined,
    resolutionNote: NOTE[i.state],
    actions: i.actions,
    acknowledged: i.state === 'ACKNOWLEDGED',
  };
}

/** Permission cards without the ones that cannot be answered now. */
export function answerable<T extends { id: string }>(
  cards: T[],
  sessionId: string,
  items: ServerAttentionItem[],
): T[] {
  const unsure = new Set(
    items
      .filter((i) => i.session_id === sessionId && i.state === 'UNVERIFIED')
      .map((i) => i.native_request_id),
  );
  return cards.filter((c) => !unsure.has(c.id));
}
