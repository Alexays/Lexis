import assert from 'node:assert/strict';
import test from 'node:test';
import { usage } from './usage.mjs';

const host = [80, 10, 100, 5, 200, 30, 0];
const helper = [81, 11, 120, 10, 100, 10, 0];
const last = [[81, 11, 220, 20, 130, 9, 0], [80, 10, 300, 75, 240, 26, 0]];

test('playback accounts for the host and helpers on their own sampling clocks', () => {
  assert.deepEqual(usage([[host, helper], last]), {
    processes: 2, cpuPercent: 45, powerMw: 500, idleWakesPerSecond: 0, maxSampledBytes: 40, endBytes: 35,
  });
});

test('rejects partial, replaced, duplicated and stale process counters', () => {
  for (const bad of [[], [host], [host, host], [[80, 20, ...host.slice(2)], helper],
    [host, helper], [[80, 10, 200, 4, 201, 30, 0], last[0]], [[80, 10, 200], last[0]]])
    assert.throws(() => usage([[host, helper], bad]));
  assert.throws(() => usage([[host], [[80, 10, 300, 75, 240, 26, 0]]]));
});
