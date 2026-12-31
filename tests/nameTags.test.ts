import test from 'node:test';
import assert from 'node:assert/strict';
import { nameTags } from '../src/lib/nameTags';
import { ROOM_SPOTS } from '../src/lib/officeLayout';

const at = (x: number, name: string, y = 460) => ({ sessionId: `${name}@${x}`, name, x, y });
// The office art is 924 units wide: about 890 px at 1280x800 and 1062 px at 1440x900.
const SCALES = [0.96, 1.15, 1.6];

test('a name is at least 10 px on the screen and never taller than the floor under the feet', () => {
  for (const scale of SCALES) {
    const tag = nameTags([at(600, 'OpenCode 07')], scale).get('OpenCode 07@600')!;
    assert.ok(tag.fontSize * scale >= 10, `${scale}: ${tag.fontSize * scale}px`);
    assert.ok(tag.height <= 12.6, `${tag.height}`);
  }
});

test('alone, the whole name is written', () => {
  assert.equal(nameTags([at(600, 'OpenCode 07')], 0.96).get('OpenCode 07@600')!.text, 'OpenCode 07');
});

test('where neighbours are close the number is written, and no two plates touch', () => {
  for (const scale of SCALES) {
    for (const [room, spots] of Object.entries(ROOM_SPOTS)) {
      const all = spots.map((s, i) => at(s.x, `OpenCode ${String(i + 40)}`, s.y));
      const tags = nameTags(all, scale);
      const row = [...all].sort((a, b) => a.x - b.x);
      for (let i = 1; i < row.length; i += 1) {
        const [l, r] = [row[i - 1], row[i]];
        const room_ = r.x - l.x - (tags.get(l.sessionId)!.width + tags.get(r.sessionId)!.width) / 2;
        assert.ok(room_ >= 1, `${room} at ${scale}: ${l.x} and ${r.x} leave ${room_}`);
      }
      for (const c of all) assert.match(tags.get(c.sessionId)!.text, /^(OpenCode )?\d+$/);
    }
  }
});

test('an alias that does not fit is cut short, not squeezed', () => {
  const tags = nameTags([at(537, 'Refactor bot', 630), at(563, 'Reviewer', 630)], 0.96);
  assert.match(tags.get('Refactor bot@537')!.text, /^R.*…$/);
});

test('characters on different floors do not crowd each other', () => {
  const tags = nameTags([at(600, 'OpenCode 01', 297), at(602, 'OpenCode 02', 460)], 0.96);
  assert.equal(tags.get('OpenCode 01@600')!.text, 'OpenCode 01');
});
