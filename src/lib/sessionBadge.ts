// E05.03: the short mark beside a session. LIVE only for a process that runs, seen over a live
// stream; everything else says what it is.
import type { ServerSession } from './api';

export interface SessionBadge {
  label: string;
  tone: 'live' | 'quiet' | 'warn';
}

export function sessionBadge(s: ServerSession, link: 'connecting' | 'live' | 'stale'): SessionBadge {
  const quiet = (label: string): SessionBadge => ({ label, tone: 'quiet' });
  const warn = (label: string): SessionBadge => ({ label, tone: 'warn' });
  if (link !== 'live') return warn('DATA LAMA');
  switch (s.status) {
    case 'queued':
      return quiet('ANTRE');
    case 'completed':
      return quiet('SELESAI');
    case 'failed':
      return warn('GAGAL');
    case 'cancelled':
      return quiet('DIBATALKAN');
    case 'starting':
    case 'running': {
      const executor = s.lifecycle?.executor.state;
      if (executor === 'disconnected' || executor === 'unresponsive') return warn('TERPUTUS');
      const runtime = s.lifecycle?.runtime_state;
      if ((executor && executor !== 'responsive') || runtime === 'unverified') return warn('BELUM PASTI');
      const coming = s.status === 'starting' || runtime === 'initializing' || runtime === 'starting';
      if (coming) return quiet('MEMULAI');
      const asks =
        (s.pending_permissions?.length ?? 0) > 0 ||
        s.attention?.some((i) => i.kind === 'permission' && i.state !== 'UNVERIFIED');
      return asks ? warn('MENUNGGU IZIN') : { label: 'LIVE', tone: 'live' };
    }
    default:
      return warn('BELUM PASTI');
  }
}
