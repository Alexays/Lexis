import assert from 'node:assert/strict';
import test from 'node:test';
import { sampleIdle, usage } from './usage.mjs';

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

test('zero package wakes can hide instructions and interrupt wakes in child processes', () => {
  const start = [[...host, 80, 5], [...helper, 200, 3]];
  const end = [[...last[0], 300, 6], [...last[1], 120, 6]];
  const totals = usage([start, end]);
  assert.equal(totals.instructions, 140);
  assert.equal(totals.interruptWakes, 4);
  assert.equal(totals.idleWakesPerSecond, 0);
  for (const bad of [last[0], [...last[0], 300], [...last[0], 199, 6], [...last[0], 300, 2]])
    assert.throws(() => usage([start, [bad, end[1]]]));
});

test('rejects totals that cannot be represented exactly across processes', () => {
  const start = [[...host, 0, 0], [...helper, 0, 0]];
  const end = [[...last[0], Number.MAX_SAFE_INTEGER, 0], [...last[1], 2, 0]];
  assert.throws(() => usage([start, end]), /overflow/);
});

test('idle disconnects DevTools before settling to avoid transport pings', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const socket = new EventTarget();
  let closing = false;
  socket.close = () => { closing = true; };
  let samples = 0;
  const done = sampleIdle(socket, performance.now(), () => samples++);
  const next = () => new Promise(resolve => setImmediate(resolve));
  assert.ok(closing);
  t.mock.timers.tick(30000);
  await next();
  assert.equal(samples, 0);
  socket.dispatchEvent(new Event('close'));
  await next();
  t.mock.timers.tick(30000);
  await next();
  assert.equal(samples, 1);
  for (let i = 2; i <= 4; i++) {
    t.mock.timers.tick(20000);
    await next();
    assert.equal(samples, i);
  }
  await done;
});
