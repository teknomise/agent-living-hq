import { test } from 'node:test';
import assert from 'node:assert/strict';
import { formatRoomLabel, resolveDockTier } from '../src/lib/dock';

test('resolveDockTier maps breakpoints', () => {
  assert.equal(resolveDockTier(0), 'narrow');
  assert.equal(resolveDockTier(429), 'narrow');
  assert.equal(resolveDockTier(539), 'narrow');
  assert.equal(resolveDockTier(540), 'compact');
  assert.equal(resolveDockTier(759), 'compact');
  assert.equal(resolveDockTier(760), 'compact-rooms');
  assert.equal(resolveDockTier(1139), 'compact-rooms');
  assert.equal(resolveDockTier(1140), 'expanded');
  assert.equal(resolveDockTier(5000), 'expanded');
});

test('formatRoomLabel title-cases words, preserves &', () => {
  assert.equal(formatRoomLabel('PRINT & STORAGE'), 'Print & Storage');
  assert.equal(formatRoomLabel('WAITING AREA'), 'Waiting Area');
  assert.equal(formatRoomLabel('RESTROOM'), 'Restroom');
});
