import { useCallback, useEffect, useRef, useState } from 'react';
import { api } from './api';
import { applyFrame, applyPage, emptyWorkspace, type WorkspaceState } from './workspaceStream';

/** The server pings every 5 s; silence this long means the connection is gone. */
const SILENT_MS = 12_000;
/** While the stream is down, what is shown is refreshed this often, and still marked as old. */
const FALLBACK_MS = 5_000;
const PAGE = 50;

/**
 * The one stream of the signed-in user. Reconnects with growing pauses; a missing frame number
 * reconnects at once. `onLost` is called when the server ends the login or cannot be reached.
 * `onAnew` is called when the server says the whole again: what was read before may be gone.
 */
export function useWorkspaceStream(principal: string | null, onLost: () => void, onAnew?: (listed: Set<string>) => void) {
  const [state, setState] = useState<WorkspaceState>(emptyWorkspace);
  const current = useRef(state);
  const lost = useRef(onLost);
  lost.current = onLost;
  const anew = useRef(onAnew);
  anew.current = onAnew;

  const set = useCallback((next: WorkspaceState) => {
    if (next === current.current) return;
    current.current = next;
    setState(next);
  }, []);

  useEffect(() => {
    // Nothing of an earlier account is kept.
    set(emptyWorkspace());
    if (principal === null) return;
    let closed = false;
    let socket: WebSocket | null = null;
    let retry: number | undefined;
    let silence: number | undefined;
    let failures = 0;
    let told = false;

    const stale = () => {
      if (current.current.link === 'live') set({ ...current.current, link: 'stale' });
    };

    const connect = () => {
      if (closed) return;
      const proto = window.location.protocol === 'https:' ? 'wss' : 'ws';
      const ws = new WebSocket(
        `${proto}://${window.location.host}/api/ws/workspace?principal=${encodeURIComponent(principal)}`,
      );
      socket = ws;
      const listening = () => {
        window.clearTimeout(silence);
        silence = window.setTimeout(() => ws.close(), SILENT_MS);
      };
      listening();
      ws.onmessage = (e) => {
        if (socket !== ws) return;
        listening();
        let frame: { kind?: string; principal?: string };
        try {
          frame = JSON.parse(String(e.data));
        } catch {
          return;
        }
        // The browser may hold another account's login by now (signed in from another tab).
        if (frame.kind === 'revoked' || (frame.principal && frame.principal !== principal)) {
          lost.current();
          return;
        }
        const applied = applyFrame(current.current, frame);
        set(applied.state);
        if (frame.kind === 'snapshot') {
          failures = 0;
          if (told) anew.current?.(new Set(Object.keys(applied.state.sessions)));
          told = true;
        }
        if (applied.resync) ws.close();
      };
      ws.onclose = () => {
        if (socket !== ws || closed) return;
        window.clearTimeout(silence);
        stale();
        failures += 1;
        // Asked again each time: a login that ended during an outage is only known once it is back.
        if (failures >= 2) lost.current();
        retry = window.setTimeout(connect, Math.min(5000, 250 * 2 ** (failures - 1)));
      };
    };
    connect();

    const fallback = window.setInterval(() => {
      if (current.current.link === 'live') return;
      void Promise.all([api.sessions({ limit: PAGE }), api.attention()])
        .then(([list, attention]) => {
          if (closed || current.current.link === 'live') return;
          set({
            ...current.current,
            sessions: {
              ...current.current.sessions,
              ...Object.fromEntries(list.sessions.map((s) => [s.id, s])),
            },
            attention: attention.items,
            counts: list.counts,
          });
        })
        .catch(() => {
          /* unreachable: what is shown stays marked as old */
        });
    }, FALLBACK_MS);

    return () => {
      closed = true;
      window.clearTimeout(retry);
      window.clearTimeout(silence);
      window.clearInterval(fallback);
      socket?.close();
    };
  }, [principal, set]);

  const loadMore = useCallback(async () => {
    const before = current.current.next;
    if (!before) return;
    const page = await api.sessions({ limit: PAGE, before });
    set(applyPage(current.current, page, before));
  }, [set]);

  return { workspace: state, loadMore };
}
