import test from 'node:test';
import assert from 'node:assert/strict';
import {
  ENTRANCE, LANES, ROOM_RECTS, ROOM_SPOTS, SETTLE_MS, placeCharacters, pointAlong, settleRooms, walkPath,
  type Held,
} from '../src/lib/officeLayout';
import type { RoomId } from '../src/types/agentHq';

const crowd = (n: number, room: RoomId, from = 0) =>
  Array.from({ length: n }, (_, i) => ({ sessionId: `s${from + i}`, room, attention: null as unknown }));
const where = (p: ReturnType<typeof placeCharacters>) => new Map(p.placed.map((c) => [c.sessionId, c.spot]));
const had = (p: ReturnType<typeof placeCharacters>) => new Map(p.placed.map((c) => [c.sessionId, { room: c.room, spot: c.spot }]));
const USED: RoomId[] = ['command', 'research', 'development', 'pantry', 'operations', 'waiting'];

test('each used room holds what its furniture allows, inside its walls', () => {
  assert.deepEqual(USED.map((r) => ROOM_SPOTS[r].length), [5, 4, 5, 4, 4, 6]);
  for (const room of USED) {
    const r = ROOM_RECTS[room];
    for (const s of ROOM_SPOTS[room]) {
      assert.ok(s.x - 12 >= r.x && s.x + 12 <= r.x + r.w, `${room} x=${s.x}`);
      assert.ok(s.y > r.y + 60 && s.y <= r.y + r.h, `${room} y=${s.y}`);
    }
    const spots = ROOM_SPOTS[room].map((s) => s.x);
    for (let i = 0; i < spots.length; i += 1) {
      for (let j = i + 1; j < spots.length; j += 1) {
        assert.ok(Math.abs(spots[i] - spots[j]) >= 20, `${room}: ${spots[i]} and ${spots[j]} overlap`);
      }
    }
  }
});

test('T17 T22 up to 50 characters: every one has a spot of its own or is counted', () => {
  for (const n of [0, 1, 3, 10, 25, 50]) {
    for (const room of USED) {
      const p = placeCharacters(crowd(n, room), null);
      const hidden = p.overflow.reduce((sum, o) => sum + o.hidden, 0);
      assert.equal(p.placed.length, Math.min(n, ROOM_SPOTS[room].length), `${n} in ${room}`);
      assert.equal(p.placed.length + hidden, n, `${n} in ${room}`);
      assert.equal(new Set(p.placed.map((c) => `${c.x}:${c.y}`)).size, p.placed.length);
      // The list of a full room has everyone who is in it, not only who is not drawn.
      if (p.overflow.length) assert.equal(p.overflow[0].sessionIds.length, n);
    }
  }
});

test('who is there keeps the spot when another comes or goes', () => {
  const three = placeCharacters(crowd(3, 'waiting'), null);
  const four = placeCharacters(crowd(4, 'waiting'), null, had(three));
  for (const c of three.placed) assert.equal(where(four).get(c.sessionId), c.spot);
  const two = placeCharacters(crowd(3, 'waiting').slice(1), null, had(three));
  assert.equal(where(two).get('s1'), where(three).get('s1'));
  assert.equal(where(two).get('s2'), where(three).get('s2'));
});

test('who is picked or asks gets a spot, and only one other gives way for each', () => {
  const all = crowd(20, 'waiting');
  const before = placeCharacters(all, null);
  all[15] = { ...all[15], attention: { kind: 'permission' } };
  const after = placeCharacters(all, 's19', had(before));
  const shown = where(after);
  assert.ok(shown.has('s15') && shown.has('s19'));
  assert.equal([...where(before)].filter(([id, spot]) => shown.get(id) === spot).length, ROOM_SPOTS.waiting.length - 2);
  assert.equal(after.overflow[0].hidden, 14);
});

test('a permission comes before any other attention', () => {
  const all = crowd(12, 'command').map((c) => ({ ...c, attention: { kind: 'failure' } as unknown }));
  all[11] = { ...all[11], attention: { kind: 'permission' } };
  assert.ok(where(placeCharacters(all, null)).has('s11'));
});

/** Every part of a way is along a floor, up or down within a few steps, or on the stairs. */
function assertWalkable(path: { x: number; y: number }[]) {
  const lanes = Object.values(LANES);
  for (let i = 1; i < path.length; i += 1) {
    const [a, b] = [path[i - 1], path[i]];
    const alongFloor = a.y === b.y && lanes.includes(a.y);
    const stepToSpot = a.x === b.x && Math.abs(a.y - b.y) <= 45;
    const onStairs = a.x >= 420 && a.x <= 492 && b.x >= 420 && b.x <= 492;
    assert.ok(alongFloor || stepToSpot || onStairs, `${JSON.stringify(a)} -> ${JSON.stringify(b)}`);
  }
}

test('the way goes by the floor, the doors and the stairs, never through a wall or a ceiling', () => {
  for (const from of USED) {
    for (const to of USED) {
      for (const a of ROOM_SPOTS[from]) {
        const b = ROOM_SPOTS[to][0];
        const path = walkPath(a, b);
        assertWalkable(path);
        assert.deepEqual(path[0], { x: a.x, y: a.y });
        assert.deepEqual(path[path.length - 1], { x: b.x, y: b.y });
      }
      assertWalkable(walkPath(ENTRANCE, ROOM_SPOTS[to][0]));
    }
  }
  const up = walkPath(ROOM_SPOTS.waiting[0], ROOM_SPOTS.command[0]);
  assert.ok(up.filter((p) => p.x >= 420 && p.x <= 492).length >= 5, 'two flights');
  assert.deepEqual(pointAlong(up, 0), { ...up[0], done: false, facingRight: false });
  assert.equal(pointAlong(up, 1e6).done, true);
});

test('a way can be taken up again from the middle of it', () => {
  const path = walkPath(ROOM_SPOTS.waiting[0], ROOM_SPOTS.command[0]);
  for (const d of [30, 150, 300, 420]) {
    const here = pointAlong(path, d);
    assertWalkable(walkPath(here, ROOM_SPOTS.pantry[0]));
  }
});

test('a short change of work does not send anyone to another room', () => {
  const at = (room: RoomId, activity: string) => [{ sessionId: 's', room, activity }] as never;
  let s = settleRooms(new Map() as Held, at('development', 'writing'), 1000);
  s = settleRooms(s.held, at('research', 'reading'), 1400);
  assert.equal(s.rooms.get('s'), 'development');
  assert.equal(s.wakeAt, 1400 + SETTLE_MS);
  // Back again before it was due: nothing happens, and the next one starts over.
  s = settleRooms(s.held, at('development', 'writing'), 2000);
  s = settleRooms(s.held, at('research', 'reading'), 3000);
  assert.equal(s.wakeAt, 3000 + SETTLE_MS);
  s = settleRooms(s.held, at('research', 'reading'), 3000 + SETTLE_MS);
  assert.equal(s.rooms.get('s'), 'research');
  assert.equal(s.wakeAt, null);
  s = settleRooms(s.held, at('command', 'disconnected'), 3001 + SETTLE_MS);
  assert.equal(s.rooms.get('s'), 'command');
});

test('a newcomer from another room does not take the spot of who is there', () => {
  const there = { sessionId: 'b', room: 'development' as RoomId, attention: null };
  const comes = { sessionId: 'a', room: 'development' as RoomId, attention: null };
  // `a` had spot 0 in research; `b` has spot 0 in development.
  const before = new Map([['a', { room: 'research' as RoomId, spot: 0 }], ['b', { room: 'development' as RoomId, spot: 0 }]]);
  const at = where(placeCharacters([comes, there], null, before));
  assert.equal(at.get('b'), 0);
  assert.equal(at.get('a'), 1);
});

test('stopping does not move an agent away from where it was working', () => {
  const at = (room: RoomId, activity: string) => [{ sessionId: 'a', room, activity: activity as never }];
  let s = settleRooms(new Map() as Held, at('operations', 'test'), 1000);
  s = settleRooms(s.held, at('development', 'stopping'), 2000);
  assert.equal(s.rooms.get('a'), 'operations');
  assert.equal(s.wakeAt, null);
});

test('old data moves nobody', () => {
  const at = (room: RoomId, activity: string, connection = 'live') =>
    [{ sessionId: 'a', room, activity: activity as never, connection: connection as never }];
  let s = settleRooms(new Map() as Held, at('development', 'writing'), 1000);
  s = settleRooms(s.held, at('research', 'reading'), 1500);
  s = settleRooms(s.held, at('research', 'reading', 'stale'), 1500 + SETTLE_MS * 2);
  assert.equal(s.rooms.get('a'), 'development');
  assert.equal(s.wakeAt, null);
});
