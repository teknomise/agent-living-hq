// Where characters sit and stand on the floorplan and how they get there. Units are those of the
// SVG; the spots follow the furniture drawn in the standby artwork.
import type { Activity } from './officeActivity';
import type { RoomId } from '../types/agentHq';

export interface Point {
  x: number;
  y: number;
}

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export const ROOM_RECTS: Record<RoomId, Rect & { floor: 'F3' | 'F2' | 'F1' }> = {
  planning: { x: 25, y: 132, w: 201, h: 166, floor: 'F3' },
  meeting: { x: 230, y: 132, w: 184, h: 166, floor: 'F3' },
  command: { x: 499, y: 132, w: 247, h: 166, floor: 'F3' },
  focus: { x: 750, y: 132, w: 173, h: 166, floor: 'F3' },

  research: { x: 25, y: 309, w: 201, h: 152, floor: 'F2' },
  print: { x: 230, y: 309, w: 184, h: 152, floor: 'F2' },
  development: { x: 499, y: 309, w: 247, h: 152, floor: 'F2' },
  pantry: { x: 750, y: 309, w: 173, h: 152, floor: 'F2' },

  operations: { x: 25, y: 474, w: 201, h: 162, floor: 'F1' },
  restroom: { x: 230, y: 474, w: 184, h: 162, floor: 'F1' },
  waiting: { x: 499, y: 474, w: 247, h: 162, floor: 'F1' },
  reception: { x: 750, y: 474, w: 173, h: 162, floor: 'F1' },
};

export interface Spot extends Point {
  /** Sits there. */
  seat?: boolean;
  /** Seen from behind: facing the desk, shelf or rack. */
  back?: boolean;
  /** The part of the artwork that stands in front of who is there. */
  cover?: Rect;
}

const chair = (x: number): Spot => ({ x, y: 460, seat: true, back: true, cover: { x: x - 9, y: 444, w: 18, h: 17 } });
const sofa = (x: number): Spot => ({ x, y: 630, seat: true, cover: { x: 528, y: 611, w: 61, h: 5 } });
const table = (x: number): Spot => ({ x, y: 460, seat: true, cover: { x: 812, y: 436, w: 54, h: 25 } });

/** As many as the furniture of the room takes; who is more is counted. */
export const ROOM_SPOTS: Record<RoomId, Spot[]> = {
  command: [
    { x: 605, y: 297, seat: true, cover: { x: 566, y: 275, w: 80, h: 24 } },
    { x: 540, y: 297, back: true },
    { x: 668, y: 297, back: true },
    { x: 513, y: 297, back: true },
    { x: 715, y: 297 },
  ],
  research: [
    { x: 141, y: 460, seat: true, cover: { x: 125, y: 437, w: 43, h: 25 } },
    { x: 56, y: 460, back: true },
    { x: 98, y: 460, back: true },
    { x: 197, y: 460 },
  ],
  development: [
    chair(612),
    chair(567),
    { x: 659, y: 460, seat: true, cover: { x: 640, y: 439, w: 39, h: 23 } },
    chair(522),
    chair(702),
  ],
  pantry: [table(830), table(853), { x: 786, y: 460 }, { x: 893, y: 460 }],
  operations: [{ x: 82, y: 630, back: true }, { x: 158, y: 630 }, { x: 49, y: 630, back: true }, { x: 207, y: 630, back: true }],
  waiting: [sofa(537), sofa(563), sofa(589), { x: 638, y: 630 }, { x: 668, y: 630 }, { x: 715, y: 630 }],
  planning: [],
  meeting: [],
  focus: [],
  print: [],
  restroom: [],
  reception: [],
};

/** The floor one walks on, in front of the furniture and through the doors between the rooms. */
export const LANES = { F3: 298, F2: 461, F1: 632 };
/** Bottom to top: the two flights of the central stairs, each with its landing. */
const FLIGHTS: Point[][] = [
  [{ x: 426, y: LANES.F1 }, { x: 486, y: 546 }, { x: 426, y: LANES.F2 }],
  [{ x: 426, y: LANES.F2 }, { x: 486, y: 379 }, { x: 426, y: LANES.F3 }],
];
/** New characters come in here. */
export const ENTRANCE: Point = { x: 890, y: LANES.F1 };

export interface Placed extends Spot {
  sessionId: string;
  room: RoomId;
  spot: number;
}

export interface Overflow {
  room: RoomId;
  /** How many of the room are not drawn. */
  hidden: number;
  /** Everyone in the room, drawn or not, the most pressing first. */
  sessionIds: string[];
}

interface Occupant {
  sessionId: string;
  room: RoomId;
  attention: unknown;
}

/**
 * A spot for as many as the room takes. The picked one and who asks come first; who had a spot
 * keeps it. `characters` are oldest first.
 */
export function placeCharacters(
  characters: Occupant[],
  selectedId: string | null,
  previous: Map<string, { room: RoomId; spot: number }> = new Map(),
): { placed: Placed[]; overflow: Overflow[] } {
  const rank = (c: Occupant) => {
    if (c.sessionId === selectedId) return 0;
    const kind = (c.attention as { kind?: string } | null)?.kind;
    if (kind === 'permission') return 1;
    return c.attention ? 2 : 3;
  };
  const rooms = new Map<RoomId, Occupant[]>();
  for (const c of characters) rooms.set(c.room, [...(rooms.get(c.room) ?? []), c]);
  const placed: Placed[] = [];
  const overflow: Overflow[] = [];
  for (const [room, here] of rooms) {
    const spots = ROOM_SPOTS[room];
    // A spot is only kept in the room it was in.
    const had = (c: Occupant) => {
      const was = previous.get(c.sessionId);
      return was?.room === room ? was.spot : undefined;
    };
    const sorted = [...here].sort(
      (a, b) => rank(a) - rank(b) || Number(had(a) === undefined) - Number(had(b) === undefined),
    );
    const shown = sorted.slice(0, spots.length);
    const taken = new Map<number, Occupant>();
    for (const c of shown) {
      const kept = had(c);
      if (kept !== undefined && kept < spots.length && !taken.has(kept)) taken.set(kept, c);
    }
    const seated = new Set(taken.values());
    let next = 0;
    for (const c of shown) {
      if (seated.has(c)) continue;
      while (taken.has(next)) next += 1;
      taken.set(next, c);
    }
    for (const [spot, c] of taken) placed.push({ ...spots[spot], sessionId: c.sessionId, room, spot });
    if (here.length > shown.length) {
      overflow.push({ room, hidden: here.length - shown.length, sessionIds: sorted.map((c) => c.sessionId) });
    }
  }
  return { placed, overflow };
}

const LANE_LIST = [LANES.F3, LANES.F2, LANES.F1];
/** The floor under a spot: the lane at or just below it. */
const laneUnder = (y: number) => LANE_LIST.find((lane) => lane >= y - 1) ?? LANES.F1;

/** Along the floor; to another floor by the stairs; never across a wall or a ceiling. */
export function walkPath(from: Point, to: Point): Point[] {
  const goal = laneUnder(to.y);
  const path: Point[] = [{ x: from.x, y: from.y }];
  const go = (p: Point) => {
    const last = path[path.length - 1];
    if (p.x !== last.x || p.y !== last.y) path.push({ x: p.x, y: p.y });
  };
  let lane: number;
  const onStairs = from.x >= 420 && from.x <= 492 && !LANE_LIST.some((l) => from.y <= l + 1 && from.y >= l - 45);
  if (onStairs) {
    // Taken up again from the stairs: on to the end of this flight, towards the goal.
    const [bottom, landing, top] = FLIGHTS[from.y > LANES.F2 ? 0 : 1];
    const up = goal < from.y;
    if (up ? from.y > landing.y : from.y < landing.y) go(landing);
    const end = up ? top : bottom;
    go(end);
    lane = end.y;
  } else {
    lane = laneUnder(from.y);
    go({ x: from.x, y: lane });
  }
  while (lane !== goal) {
    const up = goal < lane;
    const flight = FLIGHTS.find((f) => (up ? f[0].y : f[2].y) === lane)!;
    for (const p of up ? flight : [...flight].reverse()) go(p);
    lane = (up ? flight[2] : flight[0]).y;
  }
  go({ x: to.x, y: lane });
  go(to);
  return path;
}

export function pointAlong(path: Point[], distance: number): Point & { done: boolean; facingRight: boolean } {
  let left = distance;
  let facingRight = false;
  for (let i = 1; i < path.length; i += 1) {
    const [a, b] = [path[i - 1], path[i]];
    const length = Math.hypot(b.x - a.x, b.y - a.y);
    if (b.x !== a.x) facingRight = b.x > a.x;
    if (left < length) {
      const k = left / length;
      return { x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k, done: false, facingRight };
    }
    left -= length;
  }
  const end = path[path.length - 1];
  return { x: end.x, y: end.y, done: true, facingRight };
}

/** How long another kind of work has to last before it takes its agent to another room. */
export const SETTLE_MS = 4_000;

const WORK = new Set<Activity>(['starting', 'working', 'reading', 'writing', 'command', 'test']);

export type Held = Map<string, { room: RoomId; activity: Activity; next?: { room: RoomId; since: number } }>;

/**
 * The room each is shown in. A change of state moves at once; another kind of work only when it
 * lasts. A permission is asked, and a stop is carried out, from where the agent is; old data moves
 * nobody. `wakeAt` is when a move is due.
 */
export function settleRooms(
  before: Held,
  characters: { sessionId: string; room: RoomId; activity: Activity; connection?: 'live' | 'stale' | 'disconnected' }[],
  now: number,
): { rooms: Map<string, RoomId>; held: Held; wakeAt: number | null } {
  const held: Held = new Map();
  const rooms = new Map<string, RoomId>();
  let wakeAt: number | null = null;
  for (const c of characters) {
    const was = before.get(c.sessionId);
    let kept = { room: c.room, activity: c.activity } as NonNullable<ReturnType<Held['get']>>;
    if (was && (c.connection === 'stale' || c.activity === 'stopping' || (WORK.has(was.activity) && c.activity === 'waiting_permission'))) {
      kept = { room: was.room, activity: was.activity };
    } else if (was && was.room !== c.room && WORK.has(c.activity) && WORK.has(was.activity)) {
      const since = was.next?.room === c.room ? was.next.since : now;
      if (now - since < SETTLE_MS) {
        kept = { room: was.room, activity: was.activity, next: { room: c.room, since } };
        wakeAt = Math.min(wakeAt ?? Infinity, since + SETTLE_MS);
      }
    }
    held.set(c.sessionId, kept);
    rooms.set(c.sessionId, kept.room);
  }
  return { rooms, held, wakeAt };
}
