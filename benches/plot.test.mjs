import assert from 'node:assert/strict';
import test from 'node:test';
import { plot } from './plot.mjs';

function row(n, drops) {
  const process = pid => [pid, 1, 100 + n * 100, n * 10, n, 2 ** 20, 0];
  return { wall: n * 1000, t: n, frames: 24 * n, drops, corrupt: 0,
    resources: [process(1), process(2)] };
}

test('chart separates initial drops and keeps irregular sample times', () => {
  const svg = plot([row(1, 2), row(2, 2), row(5, 3)]);
  assert.match(svg, /2 initial drops/);
  assert.match(svg, /20.00 %/);
  assert.match(svg, /20.00 mW/);
  assert.match(svg, /2.00 MiB/);
  assert.match(svg, /1.00 drops/);
  assert.match(svg, /H150V/);
  assert.match(svg, /4.00 s/);
});

test('rejects reset counters and labels unavailable power', () => {
  assert.throws(() => plot([row(1, 2), row(2, 1)]), /reset/);
  const end = row(2, 0);
  for (const p of end.resources) p[4] = 1;
  assert.match(plot([row(1, 0), end]), /power unavailable/i);
  end.resources.pop();
  assert.throws(() => plot([row(1, 0), end]), /helper|changed/);
});

test('quality-only runs retain corruption and reject partial usage data', () => {
  const start = row(1, 0), end = row(2, 0);
  end.corrupt = 3;
  delete start.resources;
  assert.throws(() => plot([start, end]), /partial/);
  delete end.resources;
  const svg = plot([start, end]);
  assert.match(svg, /3 corrupt/);
  assert.equal(svg.match(/unavailable/g).length, 3);
});
