import { RoomDefinition } from '../types/agentHq';

export const ROOM_DEFINITIONS: RoomDefinition[] = [
  // Floor 3
  { id: 'planning', label: 'PLANNING ROOM', shortLabel: 'Planning', floor: 'F3', col: 0, row: 0, countBadge: 0, quickJump: true },
  { id: 'meeting', label: 'MEETING ROOM', floor: 'F3', col: 1, row: 0 },
  { id: 'command', label: 'COMMAND CENTER', shortLabel: 'Command', floor: 'F3', col: 2, row: 0, countBadge: 0, quickJump: true },
  { id: 'focus', label: 'FOCUS ROOM', floor: 'F3', col: 3, row: 0 },

  // Floor 2
  { id: 'research', label: 'RESEARCH ROOM', shortLabel: 'Research', floor: 'F2', col: 0, row: 1, countBadge: 0, quickJump: true },
  { id: 'print', label: 'PRINT & STORAGE', floor: 'F2', col: 1, row: 1, countBadge: 0 },
  { id: 'development', label: 'DEVELOPMENT ROOM', shortLabel: 'Development', floor: 'F2', col: 2, row: 1, countBadge: 1, quickJump: true },
  { id: 'pantry', label: 'PANTRY', floor: 'F2', col: 3, row: 1 },

  // Floor 1
  { id: 'operations', label: 'OPERATIONS ROOM', shortLabel: 'Operations', floor: 'F1', col: 0, row: 2, countBadge: 0, quickJump: true },
  { id: 'restroom', label: 'RESTROOM', floor: 'F1', col: 1, row: 2 },
  { id: 'waiting', label: 'WAITING AREA', shortLabel: 'Waiting', floor: 'F1', col: 2, row: 2, countBadge: 1, quickJump: true },
  { id: 'reception', label: 'RECEPTION', shortLabel: 'Reception', floor: 'F1', col: 3, row: 2, quickJump: true },
];
