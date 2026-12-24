import { useEffect, useRef, useState } from 'react';
import { initialLiveState, reduceLive, type LiveStreamState } from './liveStream';

/**
 * Subscribes to the Control Plane stream of ONE running attempt (Executor session id).
 * Every (re)connection starts from the server's authoritative snapshot; live events resume
 * strictly after its head_seq. The browser never writes to this socket.
 */
export function useAttemptStream(
  executorSessionId: string | null,
  onTerminal: () => void,
): LiveStreamState | null {
  const [state, setState] = useState<LiveStreamState | null>(null);
  const terminalRef = useRef(onTerminal);
  terminalRef.current = onTerminal;

  useEffect(() => {
    if (!executorSessionId) {
      setState(null);
      return;
    }
    let closed = false;
    let socket: WebSocket | null = null;
    let timer: number | undefined;
    let headSeq = 0;
    let current = initialLiveState(executorSessionId);
    setState(current);

    const apply = (frame: unknown) => {
      const next = reduceLive(current, frame);
      if (next === current) return;
      // The Executor went away or came back: ask the server for the whole picture.
      const executorChanged = current.executorState !== next.executorState;
      const becameTerminal = !current.terminalEvent && next.terminalEvent;
      current = next;
      headSeq = next.headSeq;
      setState(next);
      if (becameTerminal || executorChanged) terminalRef.current();
    };

    const connect = () => {
      if (closed) return;
      const proto = window.location.protocol === 'https:' ? 'wss' : 'ws';
      const url =
        `${proto}://${window.location.host}/api/ws?session_id=${encodeURIComponent(executorSessionId)}` +
        `&after_seq=${headSeq}&generation=1`;
      socket = new WebSocket(url);
      socket.onmessage = (e) => {
        try {
          apply(JSON.parse(String(e.data)));
        } catch {
          /* ignore malformed frame */
        }
      };
      socket.onclose = () => {
        current = { ...current, connected: false };
        setState(current);
        if (!closed && !current.terminalEvent) timer = window.setTimeout(connect, 1000);
      };
      socket.onerror = () => socket?.close();
    };
    connect();
    return () => {
      closed = true;
      if (timer) window.clearTimeout(timer);
      socket?.close();
    };
  }, [executorSessionId]);

  return state;
}
