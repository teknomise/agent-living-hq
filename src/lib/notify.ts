// Local notifications for what needs a human (E05.04). Each item is announced once, also across a
// reload; only ids are kept. The text names the workspace and the kind, never a command, a path or a
// reason: the operating system may show it on a locked screen.
import type { ServerAttentionItem } from './api';

export interface NotifyContext {
  /** The user turned notifications on in Agent HQ. */
  enabled: boolean;
  muted: boolean;
  /** The tab is not the one in front. */
  hidden: boolean;
  permission: 'default' | 'granted' | 'denied' | 'unsupported';
}

export interface NotifierDeps {
  load(): string[];
  save(ids: string[]): void;
  show(title: string, body: string, tag: string, onClick: () => void): { close(): void } | null;
  beep(): void;
  open(item: ServerAttentionItem): void;
}

const TEXT: Record<ServerAttentionItem['kind'], [string, string]> = {
  permission: ['Perlu keputusan Anda', 'meminta izin'],
  recovery: ['Keadaan belum pasti', 'perlu diperiksa'],
  blocked: ['Instruksi terhambat', 'perlu tindakan'],
  resource: ['Server perlu tindakan', 'tidak dapat berjalan'],
  failure: ['Eksekusi gagal', 'perlu dilihat'],
  quota: ['Penyedia model perlu tindakan', 'menunggu Anda'],
};

const KEPT = 500;

export class AttentionNotifier {
  private readonly seen: Set<string>;
  private readonly open = new Map<string, { close(): void }>();

  constructor(private readonly deps: NotifierDeps) {
    this.seen = new Set(deps.load());
  }

  /** What was shown names a workspace of this login: it goes when the page does. */
  closeAll(): void {
    for (const shown of this.open.values()) shown.close();
    this.open.clear();
  }

  update(
    items: readonly ServerAttentionItem[],
    workspaceName: (item: ServerAttentionItem) => string,
    ctx: NotifyContext,
  ): void {
    // Another tab may have announced something meanwhile.
    for (const id of this.deps.load()) this.seen.add(id);
    // Still asked, also while that cannot be checked. What is over is forgotten, so that the same
    // item, opened again later, is announced again.
    const active = new Set(items.filter((i) => i.state !== 'RESOLVED').map((i) => i.id));
    for (const [id, shown] of this.open) {
      if (!active.has(id)) {
        shown.close();
        this.open.delete(id);
      }
    }
    let forgot = false;
    for (const id of this.seen) {
      if (!active.has(id)) forgot = this.seen.delete(id);
    }
    let fresh = false;
    for (const item of items) {
      if (item.state !== 'OPEN' || this.seen.has(item.id)) continue;
      this.seen.add(item.id);
      fresh = true;
      if (ctx.enabled && ctx.hidden && ctx.permission === 'granted') {
        const [title, verb] = TEXT[item.kind];
        const shown = this.deps.show(
          `Agent HQ — ${title}`,
          `OpenCode di workspace ${workspaceName(item)} ${verb}.`,
          item.id,
          () => this.deps.open(item),
        );
        if (shown) this.open.set(item.id, shown);
      }
    }
    if (fresh || forgot) this.deps.save([...this.seen].slice(-KEPT));
    if (!fresh) return;
    if (ctx.enabled && !ctx.muted) this.deps.beep();
  }
}
