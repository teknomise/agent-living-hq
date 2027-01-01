// E05.06: the few lines a small panel or a short permission card says. Pure; only what the page
// already holds, never a guess.
import type { ConversationTimelineItem, RuntimePermission, ToolActivity } from '../types/agentHq';

/** Markdown without its signs, on one line. */
export function plain(text: string): string {
  return text
    .replace(/```[\s\S]*?(```|$)/g, ' [kode] ')
    .replace(/^\s*\|?[\s:|-]*-{3}[\s:|-]*$/gm, ' ')
    .replace(/^\s*(#{1,6}\s+|>\s?|[-*+]\s+|\d+\.\s+)/gm, '')
    .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/(\*\*|__|`)/g, '')
    .replace(/\|/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

/** What fits on a card and can be read there without scrolling. */
const CARD = 120;
/** Requests that change files: without the change itself there is nothing to have read. */
const CHANGES = /edit|write|patch/i;
export const NO_CONTENT = 'Runtime tidak menyertakan isi perubahan.';
export const unseenChange = (p: RuntimePermission): boolean => !p.patch && CHANGES.test(p.action);

export interface PermissionBrief {
  target: string;
  summary: string | null;
  /** The card shows all there is to the request: it may be approved from the card. */
  whole: boolean;
}

export function permissionBrief(p: RuntimePermission): PermissionBrief {
  const all = p.resources.join(', ');
  const whole = !p.patch && !p.extra && !unseenChange(p) && all.length <= CARD && !all.includes('\n') && (p.message?.length ?? 0) <= CARD;
  if (whole) return { target: all || '(tanpa sumber daya disebut)', summary: null, whole };
  const first = (p.resources[0] ?? '(tanpa sumber daya disebut)').split('\n')[0];
  const target = `${first.length > CARD ? `${first.slice(0, CARD)}…` : first}${p.resources.length > 1 ? ` (+${p.resources.length - 1} lainnya)` : ''}`;
  if (!p.patch) return { target, summary: unseenChange(p) ? NO_CONTENT : 'Isinya lebih panjang dari kartu ini.', whole };
  const lines = p.patch.split('\n');
  const added = lines.filter((l) => l.startsWith('+') && !l.startsWith('+++')).length;
  const removed = lines.filter((l) => l.startsWith('-') && !l.startsWith('---')).length;
  return { target, summary: `Perubahan: +${added} baris, −${removed} baris`, whole };
}

const TOOL_STATE: Record<ToolActivity['status'], string> = {
  done: 'selesai', failed: 'gagal', denied: 'ditolak', running: 'berjalan', pending: 'menunggu',
  waiting: 'menunggu izin', interrupted: 'tidak selesai', unknown: 'tidak diketahui',
};

export interface WorkSummary {
  /** The latest instruction. */
  task: string | null;
  /** The last thing seen of its execution. */
  latest: string | null;
}

export function workSummary(timeline: ConversationTimelineItem[]): WorkSummary {
  let task: string | null = null;
  let latest: string | null = null;
  for (const item of timeline) {
    if (item.kind === 'user_message') {
      task = plain(item.text);
      latest = null;
    } else if (item.kind === 'agent_message') {
      const tool = item.activities?.at(-1);
      const open = tool && tool.status !== 'done';
      const words = plain(item.text);
      latest =
        open || (tool && !words)
          ? `${tool.title} (${TOOL_STATE[tool.status]})`
          : (item.notices?.find((n) => n.tone !== 'info')?.title ?? (words || latest));
    }
  }
  return { task, latest };
}
