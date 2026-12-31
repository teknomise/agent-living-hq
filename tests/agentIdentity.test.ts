import test from 'node:test';
import assert from 'node:assert/strict';
import { PRESETS, SKIN_TONES, agentName, lookOf } from '../src/lib/agentIdentity';

const ids = Array.from({ length: 400 }, (_, i) => `ses-${(i * 2654435761 % 4294967296).toString(16).padStart(8, '0')}`);

test('at least six looks that differ by more than a colour', () => {
  assert.ok(PRESETS.length >= 6);
  const shapes = PRESETS.map((p) => [p.hair, p.outfit, p.accessory].join());
  assert.equal(new Set(shapes).size, PRESETS.length);
  for (let i = 0; i < PRESETS.length; i += 1) {
    for (let j = i + 1; j < PRESETS.length; j += 1) {
      const [a, b] = [PRESETS[i], PRESETS[j]];
      const differs = [a.hair !== b.hair, a.outfit !== b.outfit, a.accessory !== b.accessory].filter(Boolean).length;
      assert.ok(differs >= 2, `${i} and ${j}`);
    }
  }
});

test('the look comes from the session id alone and every look is used', () => {
  assert.deepEqual(lookOf(ids[7]), lookOf(ids[7]));
  assert.equal(new Set(ids.map((id) => lookOf(id).preset)).size, PRESETS.length);
  for (const id of ids) assert.ok(SKIN_TONES.includes(lookOf(id).skin));
});

test('a name that reads: the number of the session, or the chosen alias', () => {
  const made = { principal: 'owner', display_name: 'owner', provenance: 'initial-provisioning' };
  assert.equal(agentName(1, '7F3A', null), 'OpenCode 01');
  assert.equal(agentName(12, '7F3A', made), 'OpenCode 12');
  assert.equal(agentName(2, '7F3A', { ...made, display_name: 'Rani', provenance: 'user' }), 'Rani 02');
  assert.equal(agentName(123, '7F3A', null), 'OpenCode 123');
  // Not numbered yet (just made, not in the stream): still not two alike.
  assert.equal(agentName(undefined, '7F3A', null), 'OpenCode 7F3A');
});
