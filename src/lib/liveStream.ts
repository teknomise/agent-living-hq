// Live attempt stream reducer (POC07 R1 snapshot semantics).
//
// The Control Plane WebSocket sends ONE snapshot (phase, output_tail, cursor.stream_seq = the
// authoritative head_seq H) and then live events strictly after H. This reducer:
//  * replaces local state with the snapshot (never merges it with older text),
//  * drops any event with stream_seq <= head (a duplicate can never double the transcript),
//  * reports a gap when an event skips ahead, and
//  * treats resync_required as a fresh snapshot.
// Pure and unit-tested; the React hook only moves frames in and out of it.

export interface LiveStreamState {
  executorSessionId: string;
  connected: boolean;
  hasSnapshot: boolean;
  phase: string | null;
  /** Text since the snapshot baseline (the snapshot carries at most the last 16 KiB). */
  text: string;
  headSeq: number;
  nativeSessionId: string | null;
  terminalEvent: string | null;
  snapshots: number;
  resyncs: number;
  gaps: number;
  duplicatesIgnored: number;
  /** Set when the snapshot baseline may not hold the whole transcript. */
  baselineTruncated: boolean;
  /** Executor state named by the last lifecycle frame (E04.02); null = nothing unusual was told. */
  executorState: string | null;
}

export function initialLiveState(executorSessionId: string): LiveStreamState {
  return {
    executorSessionId,
    connected: false,
    hasSnapshot: false,
    phase: null,
    text: '',
    headSeq: 0,
    nativeSessionId: null,
    terminalEvent: null,
    snapshots: 0,
    resyncs: 0,
    gaps: 0,
    duplicatesIgnored: 0,
    baselineTruncated: false,
    executorState: null,
  };
}

const TAIL_LIMIT = 16384;

export function reduceLive(state: LiveStreamState, frame: unknown): LiveStreamState {
  if (!frame || typeof frame !== 'object') return state;
  const msg = frame as Record<string, any>; // eslint-disable-line @typescript-eslint/no-explicit-any
  switch (msg.kind) {
    case 'snapshot':
    case 'resync_required': {
      const snap = (msg.kind === 'snapshot' ? msg : msg.snapshot ?? {}) as Record<string, any>; // eslint-disable-line @typescript-eslint/no-explicit-any
      const tail = typeof snap.output_tail === 'string' ? snap.output_tail : '';
      const phase = typeof snap.phase === 'string' ? snap.phase : null;
      return {
        ...state,
        connected: true,
        hasSnapshot: true,
        phase,
        text: tail,
        headSeq: Number(msg.cursor?.stream_seq ?? 0),
        nativeSessionId:
          typeof snap.opencode_session_id === 'string' ? snap.opencode_session_id : state.nativeSessionId,
        terminalEvent: phase && ['COMPLETED', 'FAILED', 'CANCELLED'].includes(phase) ? phase : state.terminalEvent,
        snapshots: state.snapshots + 1,
        resyncs: state.resyncs + (msg.kind === 'resync_required' ? 1 : 0),
        baselineTruncated: tail.length >= TAIL_LIMIT,
      };
    }
    case 'event': {
      const ev = msg.event as Record<string, any> | undefined; // eslint-disable-line @typescript-eslint/no-explicit-any
      if (!ev || typeof ev.stream_seq !== 'number') return state;
      if (!state.hasSnapshot) return state; // never apply events before the baseline
      if (ev.stream_seq <= state.headSeq) {
        return { ...state, duplicatesIgnored: state.duplicatesIgnored + 1 };
      }
      let next: LiveStreamState = { ...state, headSeq: ev.stream_seq };
      if (ev.stream_seq > state.headSeq + 1) next = { ...next, gaps: next.gaps + 1 };
      if (ev.event_type === 'pty.output' && typeof ev.payload?.text === 'string') {
        next = { ...next, text: next.text + ev.payload.text };
      } else if (ev.event_type === 'opencode.event' && ev.payload?.event) {
        // Official server API event: kept as one JSON line, same as the persisted transcript.
        next = { ...next, text: `${next.text}${JSON.stringify(ev.payload.event)}\n` };
      } else if (ev.event_type === 'opencode.session' && typeof ev.payload?.native_session_id === 'string') {
        next = { ...next, nativeSessionId: ev.payload.native_session_id };
      } else if (ev.event_type === 'execution.completed') {
        next = { ...next, phase: 'COMPLETED', terminalEvent: 'COMPLETED' };
      } else if (ev.event_type === 'execution.failed') {
        next = { ...next, phase: 'FAILED', terminalEvent: 'FAILED' };
      } else if (ev.event_type === 'execution.cancelled') {
        next = { ...next, phase: 'CANCELLED', terminalEvent: 'CANCELLED' };
      } else if (ev.event_type === 'execution.executing') {
        next = { ...next, phase: 'RUNNING' };
      }
      return next;
    }
    case 'lifecycle':
      return typeof msg.executor?.state === 'string' ? { ...state, executorState: msg.executor.state } : state;
    case 'gap':
      return { ...state, gaps: state.gaps + 1 };
    default:
      return state; // heartbeat / revoked / unknown frames never change the transcript
  }
}
