import assert from 'node:assert/strict';
import test from 'node:test';
import { playbackWindow } from './quality.mjs';

const first = { wall: 1000, t: 1, frames: 40, drops: 1, corrupt: 0 };
const last = { wall: 6000, t: 6, frames: 160, drops: 2, corrupt: 0 };

test('renderer deltas separate startup losses and steady playback', () => {
  assert.deepEqual(playbackWindow([first, last]),
    { elapsedMs: 5000, advancedMs: 5000, frames: 120, drops: 1, corrupt: 0, initialDrops: 1, initialCorrupt: 0, totalDrops: 2, totalCorrupt: 0 });
});

test('reject missing, stalled, reset and malformed counters', () => {
  for (const patch of [{ frames: 40 }, { t: 1 }, { frames: 0 }, { drops: 0 },
    { drops: undefined }, { corrupt: -1 }, { wall: NaN }]) {
    assert.throws(() => playbackWindow([first, { ...last, ...patch }]));
  }
  assert.throws(() => playbackWindow([{ ...first, frames: 0 }, last]));
  assert.throws(() => playbackWindow([first]));
});

test('a late answer followed by a frozen counter cannot certify the interval', async () => {
  const { freshSnapshot } = await import('./quality.mjs');
  const read = frames => async () => ({ ...first, frames: frames.length > 1 ? frames.shift() : frames[0] });
  const wait = async () => {};
  await assert.rejects(freshSnapshot(read([40, 43]), wait), /stale/);
  await assert.rejects(freshSnapshot(read([40, 0, 43, 45]), wait), /invalid/);
  assert.equal((await freshSnapshot(read([40, 43, 43, 160]), wait)).frames, 160);
});
