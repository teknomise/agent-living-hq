import { useEffect, useRef, useState } from 'react';
import { shownIdentity } from './api';
import { initialLiveState, reduceLive, type LiveStreamState } from './liveStream';

/** What each running attempt has sent this page, so that leaving a session loses nothing. */
const received = new Map<string, LiveStreamState>();

let era = 0;

/** What the attempts of an account said goes with its view. */
export function forgetLiveStreams(): void {
  era += 1;
  received.clear();
}

/** What attempts that may not be read any more have sent goes. */
export function forgetLiveStreamsOf(executorSessionIds: string[]): void {
  for (const id of executorSessionIds) received.delete(id);
}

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
    const mine = era;
    let socket: WebSocket | null = null;
    let timer: number | undefined;
    // Closed without a word (a login or a right that ended): asked again less and less often.
    let failures = 0;
    let current = received.get(executorSessionId) ?? initialLiveState(executorSessionId);
    let headSeq = current.headSeq;
    setState(current);

    const apply = (frame: unknown) => {
      const next = reduceLive(current, frame);
      if (next === current) return;
      // The Executor went away or came back: ask the server for the whole picture.
      const executorChanged = current.executorState !== next.executorState;
      const becameTerminal = !current.terminalEvent && next.terminalEvent;
      current = next;
      received.set(executorSessionId, next);
      headSeq = next.headSeq;
      setState(next);
      if (becameTerminal || executorChanged) terminalRef.current();
    };

    const connect = () => {
      if (closed) return;
      const proto = window.location.protocol === 'https:' ? 'wss' : 'ws';
      const principal = shownIdentity();
      const url =
        `${proto}://${window.location.host}/api/ws?session_id=${encodeURIComponent(executorSessionId)}` +
        `&after_seq=${headSeq}&generation=1` +
        (principal === null ? '' : `&principal=${encodeURIComponent(principal)}`);
      socket = new WebSocket(url);
      socket.onmessage = (e) => {
        // A frame still on its way when the view was let go of is nobody's.
        if (closed || mine !== era) return;
        try {
          const frame = JSON.parse(String(e.data)) as { principal?: string };
          if (frame.principal && frame.principal !== shownIdentity()) return;
          failures = 0;
          apply(frame);
        } catch {
          /* ignore malformed frame */
        }
      };
      socket.onclose = () => {
        // The answer to our own close may come after another session is shown.
        if (closed) return;
        current = { ...current, connected: false };
        setState(current);
        failures += 1;
        if (!current.terminalEvent) timer = window.setTimeout(connect, Math.min(5000, 1000 * failures));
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

  if (!executorSessionId) return null;
  // The effect runs after the first render of another session: give what it already sent.
  return state?.executorSessionId === executorSessionId ? state : (received.get(executorSessionId) ?? null);
}
