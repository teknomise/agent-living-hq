export type DockTier = 'expanded' | 'compact-rooms' | 'compact' | 'narrow';

export function resolveDockTier(width: number): DockTier {
  if (width >= 1140) return 'expanded';
  if (width >= 760) return 'compact-rooms';
  if (width >= 540) return 'compact';
  return 'narrow';
}

export function formatRoomLabel(label: string): string {
  return label
    .split(' ')
    .map((w) => (w === '&' ? '&' : w.charAt(0) + w.slice(1).toLowerCase()))
    .join(' ');
}
