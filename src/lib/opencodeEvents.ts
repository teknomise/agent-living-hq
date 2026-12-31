// Parser for the OpenCode event lines Agent HQ keeps per attempt. Two shapes, both observed
// from the real OpenCode v2.5.1 runtime and both kept verbatim by the Executor:
//  * official server API events (`session.text.delta`, `session.tool.*`, `session.step.ended`,
//    `permission.*`, `session.execution.*`; native `data.sessionID`) — the E03 transport;
//  * the POC03 `opencode run --format json` shape (`step_start` / `tool_use` / `text` /
//    `step_finish`, each carrying `sessionID` and a `part`) — the explicit CLI fallback.
// Pure; nothing is invented: only what the runtime emitted becomes a timeline item.
import type { ToolActivity } from '../types/agentHq';

export interface ParsedRun {
  texts: string[];
  activities: ToolActivity[];
  errors: string[];
  /** Non-JSON, non-empty lines the runtime printed (kept verbatim, never dropped). */
  rawLines: string[];
  steps: number;
  finishReason: string | null;
  cost: number;
  tokens: { input: number; output: number; reasoning: number };
  /** Event objects whose `type` this parser does not know (counted, not rendered as content). */
  unknownEvents: number;
  nativeSessionId: string | null;
  /** E05.07: the runtime reported that a permission request was answered with "reject". */
  denied: boolean;
  /** The provider refused for a used-up allowance, by the type of its error. */
  limited: boolean;
}

// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-9;?]*[A-Za-z]/g;

function iconFor(tool: string): ToolActivity['icon'] {
  const t = tool.toLowerCase();
  if (['write', 'edit', 'read', 'patch', 'multiedit'].includes(t)) return 'doc';
  if (['grep', 'glob', 'search', 'websearch', 'webfetch', 'list'].includes(t)) return 'search';
  return 'terminal';
}

function brief(input: unknown): string {
  if (!input || typeof input !== 'object') return '';
  const record = input as Record<string, unknown>;
  for (const key of ['path', 'filePath', 'file_path', 'command', 'pattern', 'url', 'query']) {
    const v = record[key];
    if (typeof v === 'string' && v) return v.length > 80 ? `${v.slice(0, 77)}…` : v;
  }
  return '';
}

function duration(time: unknown): string {
  if (time && typeof time === 'object') {
    const { start, end } = time as { start?: unknown; end?: unknown };
    if (typeof start === 'number' && typeof end === 'number' && end >= start) {
      const ms = end - start;
      return ms < 1000 ? `${ms}ms` : `${(ms / 1000).toFixed(1)}s`;
    }
  }
  return '—';
}

interface ApiParseState {
  textIndex: Map<string, number>;
  toolIndex: Map<string, number>;
  toolName: Map<string, string>;
  toolStart: Map<string, number>;
  /** Permission request id -> the tool that asked. */
  asked: Map<string, string>;
}

function contentText(content: unknown): string {
  if (!Array.isArray(content)) return '';
  return content
    .map((c) => (c && typeof c === 'object' && typeof (c as { text?: unknown }).text === 'string' ? (c as { text: string }).text : ''))
    .join('');
}

/** Official server API events (E03 transport). Returns true when the event was recognised. */
function applyApiEvent(run: ParsedRun, st: ApiParseState, event: Record<string, unknown>): boolean {
  const type = event.type;
  if (typeof type !== 'string') return false;
  if (!type.startsWith('session.') && !type.startsWith('permission.')) return false;
  const data = (event.data ?? {}) as Record<string, unknown>;
  const created = typeof event.created === 'number' ? event.created : 0;
  if (!run.nativeSessionId && typeof data.sessionID === 'string') run.nativeSessionId = data.sessionID;
  const toolId = typeof data.id === 'string' ? data.id : '';
  const upsertTool = (patch: Partial<ToolActivity>) => {
    let idx = st.toolIndex.get(toolId);
    if (idx === undefined) {
      idx = run.activities.length;
      st.toolIndex.set(toolId, idx);
      run.activities.push({ id: toolId || `tool-${idx}`, title: 'tool', status: 'pending', icon: 'terminal', duration: '—', detail: 'pending' });
    }
    run.activities[idx] = { ...run.activities[idx], ...patch };
  };
  if (type === 'permission.asked') {
    const source = (data.source ?? {}) as { id?: unknown };
    if (typeof data.id === 'string' && typeof source.id === 'string') st.asked.set(data.id, source.id);
    return true;
  }
  if (type === 'permission.replied') {
    if (data.reply !== 'reject') return true;
    run.denied = true;
    // The tool that asked; without that word, only one open tool can be meant.
    const open = run.activities.filter((a) => a.status === 'running' || a.status === 'pending');
    const id = st.asked.get(String(data.requestID ?? '')) ?? (open.length === 1 ? open[0].id : undefined);
    const idx = id === undefined ? undefined : st.toolIndex.get(id);
    if (idx !== undefined) run.activities[idx] = { ...run.activities[idx], status: 'denied', detail: 'ditolak' };
    return true;
  }
  switch (type) {
    case 'session.text.delta': {
      const delta = typeof data.delta === 'string' ? data.delta : '';
      const key = `${String(data.assistantMessageID ?? '')}:${String(data.ordinal ?? 0)}`;
      const idx = st.textIndex.get(key);
      if (idx === undefined) {
        st.textIndex.set(key, run.texts.length);
        run.texts.push(delta);
      } else {
        run.texts[idx] += delta;
      }
      return true;
    }
    case 'session.tool.input.started': {
      const name = typeof data.name === 'string' ? data.name : 'tool';
      st.toolName.set(toolId, name);
      if (created) st.toolStart.set(toolId, created);
      upsertTool({ title: name, status: 'running', icon: iconFor(name), detail: 'running' });
      return true;
    }
    case 'session.tool.called': {
      const name = st.toolName.get(toolId) ?? 'tool';
      const target = brief(data.input);
      if (created && !st.toolStart.has(toolId)) st.toolStart.set(toolId, created);
      upsertTool({ title: target ? `${name}: ${target}` : name, status: 'running', icon: iconFor(name) });
      return true;
    }
    case 'session.tool.success':
    case 'session.tool.failed':
    case 'session.tool.error': {
      const started = st.toolStart.get(toolId);
      const ms = started && created >= started ? created - started : null;
      const error = (data.error ?? {}) as { message?: unknown };
      const output =
        contentText(data.content) ||
        (typeof data.message === 'string' ? data.message : '') ||
        (typeof error.message === 'string' ? error.message : '');
      const failed = type !== 'session.tool.success';
      const refused = failed && run.activities[st.toolIndex.get(toolId) ?? -1]?.status === 'denied';
      upsertTool({
        status: refused ? 'denied' : failed ? 'failed' : 'done',
        output: output || undefined,
        duration: ms === null ? '—' : ms < 1000 ? `${ms}ms` : `${(ms / 1000).toFixed(1)}s`,
        detail: failed ? `error — ${output || 'tool failed'}` : output || 'completed',
      });
      return true;
    }
    case 'session.step.ended': {
      run.steps += 1;
      if (typeof data.finish === 'string') run.finishReason = data.finish;
      if (typeof data.cost === 'number') run.cost += data.cost;
      const tokens = (data.tokens ?? {}) as Record<string, unknown>;
      for (const k of ['input', 'output', 'reasoning'] as const) {
        if (typeof tokens[k] === 'number') run.tokens[k] += tokens[k] as number;
      }
      return true;
    }
    case 'session.step.failed':
    case 'session.execution.failed': {
      const err = (data.error ?? {}) as Record<string, unknown>;
      // The same types the server holds a model back for (quota.rs).
      if (typeof err.type === 'string' && /^provider\.(quota|free-limit|go-limit|budget-limit|model-budget-limit|chatgpt-limit|chatgpt-workspace-limit)$/.test(err.type)) run.limited = true;
      const msg =
        (typeof data.message === 'string' && data.message) ||
        (typeof data.reason === 'string' && data.reason) ||
        (typeof err.message === 'string' && err.message) ||
        'runtime error';
      // After a refusal the runtime says only that it was interrupted: that is the refusal again.
      if (run.denied && /^(step interrupted|permission rejected)$/i.test(msg)) return true;
      // The runtime reports one failure for the step and again for the execution.
      if (!run.errors.includes(msg)) run.errors.push(msg);
      return true;
    }
    default:
      // execution.started/succeeded/interrupted, usage, inbox: lifecycle evidence,
      // not content. Counted as known so they never inflate unknownEvents.
      return true;
  }
}

export function parseOpenCodeOutput(text: string, opts: { complete?: boolean } = {}): ParsedRun {
  const run: ParsedRun = {
    texts: [],
    activities: [],
    errors: [],
    rawLines: [],
    steps: 0,
    finishReason: null,
    cost: 0,
    tokens: { input: 0, output: 0, reasoning: 0 },
    unknownEvents: 0,
    nativeSessionId: null,
    denied: false,
    limited: false,
  };
  const apiState: ApiParseState = { textIndex: new Map(), toolIndex: new Map(), toolName: new Map(), toolStart: new Map(), asked: new Map() };
  const lines = text.replace(ANSI, '').split(/\r?\n/);
  // While streaming, the last line may be an unfinished JSON object: wait for its newline.
  const lastIndex = lines.length - 1;
  lines.forEach((raw, index) => {
    const line = raw.trim();
    if (!line) return;
    if (!line.startsWith('{')) {
      run.rawLines.push(line);
      return;
    }
    let event: Record<string, unknown>;
    try {
      event = JSON.parse(line) as Record<string, unknown>;
    } catch {
      if (index === lastIndex && opts.complete === false) return;
      run.rawLines.push(line);
      return;
    }
    if (applyApiEvent(run, apiState, event)) return;
    if (!run.nativeSessionId && typeof event.sessionID === 'string') {
      run.nativeSessionId = event.sessionID;
    }
    const part = (event.part ?? {}) as Record<string, unknown>;
    switch (event.type) {
      case 'step_start':
        run.steps += 1;
        break;
      case 'step_finish': {
        if (typeof part.reason === 'string') run.finishReason = part.reason;
        if (typeof part.cost === 'number') run.cost += part.cost;
        const tokens = (part.tokens ?? {}) as Record<string, unknown>;
        for (const k of ['input', 'output', 'reasoning'] as const) {
          if (typeof tokens[k] === 'number') run.tokens[k] += tokens[k] as number;
        }
        break;
      }
      case 'text':
        if (typeof part.text === 'string' && part.text.trim()) run.texts.push(part.text);
        break;
      case 'tool_use': {
        const state = (part.state ?? {}) as Record<string, unknown>;
        const tool = typeof part.tool === 'string' ? part.tool : 'tool';
        const status = state.status;
        const id =
          (typeof part.id === 'string' && part.id) ||
          (typeof part.partID === 'string' && part.partID) ||
          `tool-${run.activities.length}`;
        const target = brief(state.input);
        const output = typeof state.output === 'string' ? state.output : '';
        run.activities.push({
          id,
          title: target ? `${tool}: ${target}` : tool,
          status: status === 'completed' ? 'done' : status === 'error' ? 'failed' : status === 'running' ? 'running' : 'pending',
          output: output || undefined,
          icon: iconFor(tool),
          duration: duration(state.time),
          detail: status === 'error' ? `error — ${output || 'tool failed'}` : output || String(status ?? 'pending'),
        });
        break;
      }
      case 'error': {
        const err = (event.error ?? part) as Record<string, unknown>;
        const data = (err.data ?? {}) as Record<string, unknown>;
        const msg =
          (typeof data.message === 'string' && data.message) ||
          (typeof err.message === 'string' && err.message) ||
          (typeof err.name === 'string' && err.name) ||
          'runtime error';
        if (!run.errors.includes(msg)) run.errors.push(msg);
        break;
      }
      default:
        run.unknownEvents += 1;
    }
  });
  return run;
}
