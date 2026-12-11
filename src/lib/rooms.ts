import type { RoomId } from '../types/agentHq';
import { ROOM_DEFINITIONS } from '../data/rooms';

const KEYWORD_ROOM_MATCHERS: { needle: string; roomId: RoomId }[] = [
  { needle: 'DEVELOPMENT', roomId: 'development' },
  { needle: 'RESEARCH', roomId: 'research' },
  { needle: 'OPERATIONS', roomId: 'operations' },
  { needle: 'COMMAND', roomId: 'command' },
  { needle: 'PLANNING', roomId: 'planning' },
];

/** Map a human room label (e.g. "DEVELOPMENT ROOM") to a room id. */
export function findRoomForTask(roomLabel: string): RoomId {
  const trimmed = roomLabel.trim();
  const upper = trimmed.toUpperCase();

  // Canonical id / label / shortLabel match first (all twelve rooms).
  const exact = ROOM_DEFINITIONS.find(
    (r) =>
      r.id.toUpperCase() === upper ||
      r.label.toUpperCase() === upper ||
      (r.shortLabel?.toUpperCase() ?? '') === upper
  );
  if (exact) return exact.id;

  // Keyword matching preserves prior substring behavior.
  for (const matcher of KEYWORD_ROOM_MATCHERS) {
    if (upper.includes(matcher.needle)) return matcher.roomId;
  }
  return 'waiting';
}
