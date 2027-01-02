// E05 batch 5.3: reads the terminal of ONE attempt: first what is kept (`GET`), then what follows
// (`/ws/terminal`) from the last record taken. Nothing is ever sent to the server on the socket.
// What was read lives only in this page; it goes when the server refuses, and with the view.

import { useEffect, useRef, useState } from 'react';
import { ApiError, api, shownIdentity } from './api';
import { applyPage, emptyFeed, isFinal, validPage, type Feed, type Link, type Op, type TerminalPage } from './terminal';

/** What is shown is confirmed this often: rights can end while nothing arrives. */
const RECHECK_MS = 10_000;

export interface TerminalSink {
  write(ops: Op[]): void;
  /** Everything shown of this attempt is taken back. */
  clear(): void;
}

const refused = (e: unknown) =>
  e instanceof ApiError && ([401, 403, 404].includes(e.status) || ['REVOKED', 'IDENTITY_CHANGED', 'STALE_IDENTITY'].includes(e.code));

/** `access` grows when the server says that what the account may see has changed: asked at once. */
export function useTerminalFeed(sessionId: string, attemptId: string, sink: TerminalSink, access: number): { feed: Feed; link: Link } {
  const [view, setView] = useState<{ feed: Feed; link: Link }>({ feed: emptyFeed(), link: 'loading' });
  const to = useRef(sink);
  to.current = sink;
  const askAgain = useRef<() => void>(() => {});
  useEffect(() => {
    if (access) askAgain.current();
  }, [access]);

  useEffect(() => {
    let closed = false;
    let feed = emptyFeed();
    let link: Link = 'loading';
    let final = false;
    let socket: WebSocket | null = null;
    let retry: number | undefined;
    let busy = false;
    // Asked to connect while a read was under way: done when that read is.
    let wanted = false;
    let failures = 0;
    const show = () => setView({ feed, link });
    const drop = () => {
      const old = socket;
      socket = null;
      old?.close();
    };
    const deny = () => {
      closed = true;
      drop();
      feed = emptyFeed();
      link = 'denied';
      to.current.clear();
      show();
    };

    const take = (raw: unknown): TerminalPage | null => {
      const page = validPage(raw, sessionId, attemptId);
      if (!page) return null;
      const next = applyPage(feed, page);
      feed = next.feed;
      final = isFinal(page);
      to.current.write(next.ops);
      return page;
    };

    const later = () => {
      window.clearTimeout(retry);
      failures += 1;
      link = navigator.onLine === false || failures >= 3 ? 'offline' : 'reconnecting';
      show();
      retry = window.setTimeout(() => void connect(), Math.min(5000, 500 * failures));
    };

    /** All that is kept after the cursor; false = it could not be read now. */
    const read = async (): Promise<boolean> => {
      for (;;) {
        const raw = await api.terminal(sessionId, attemptId, feed.after);
        if (closed) return false;
        const page = take(raw);
        if (!page) return false;
        if (!page.has_more) return true;
        show();
      }
    };

    const listen = () => {
      const proto = window.location.protocol === 'https:' ? 'wss' : 'ws';
      const principal = shownIdentity();
      const ws = new WebSocket(
        `${proto}://${window.location.host}/api/ws/terminal?session_id=${encodeURIComponent(sessionId)}` +
          `&attempt_id=${encodeURIComponent(attemptId)}&after=${feed.after}` +
          (principal === null ? '' : `&principal=${encodeURIComponent(principal)}`),
      );
      socket = ws;
      ws.onmessage = (e) => {
        if (closed || socket !== ws) return;
        let frame: unknown;
        try {
          frame = JSON.parse(String(e.data));
        } catch {
          return;
        }
        // Said only when access has definitely ended: the screen goes at once, whatever a
        // further question would meet.
        if ((frame as { kind?: string } | null)?.kind === 'revoked') return deny();
        if (!take(frame)) return;
        failures = 0;
        link = 'open';
        show();
      };
      ws.onclose = () => {
        if (closed || socket !== ws) return;
        socket = null;
        // Closed by the server after its last frame: nothing more will come.
        if (!final) later();
      };
    };

    const connect = async () => {
      if (closed) return;
      if (busy) {
        wanted = true;
        return;
      }
      busy = true;
      wanted = false;
      window.clearTimeout(retry);
      drop();
      try {
        if (!(await read())) {
          if (!closed) later();
          return;
        }
        // After refused streams it is the stream's first words that say the link is back.
        if (failures === 0 || final) {
          link = 'open';
          show();
        } else show();
        if (!final) listen();
      } catch (e) {
        if (closed) return;
        if (refused(e)) deny();
        else later();
      } finally {
        free();
      }
    };
    const free = () => {
      busy = false;
      if (wanted && !closed) void connect();
    };

    const recheck = window.setInterval(() => {
      if (closed || busy || link !== 'open') return;
      busy = true;
      void read()
        .then((ok) => {
          if (ok && !closed) show();
        })
        .catch((e) => {
          if (closed) return;
          if (refused(e)) deny();
          else {
            drop();
            later();
          }
        })
        .finally(free);
    }, RECHECK_MS);

    const offline = () => {
      if (closed) return;
      window.clearTimeout(retry);
      drop();
      link = 'offline';
      show();
    };
    const online = () => {
      failures = 0;
      void connect();
    };
    window.addEventListener('offline', offline);
    window.addEventListener('online', online);

    askAgain.current = () => void connect();
    setView({ feed, link });
    void connect();
    return () => {
      closed = true;
      window.clearTimeout(retry);
      window.clearInterval(recheck);
      window.removeEventListener('offline', offline);
      window.removeEventListener('online', online);
      drop();
    };
  }, [sessionId, attemptId]);

  return view;
}
