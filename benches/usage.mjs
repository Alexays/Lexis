import { once } from 'node:events';
import timers from 'node:timers/promises';
import { execFileSync } from 'node:child_process';

export function sampleUsage(program, pid) {
  return execFileSync(program, [String(pid)], { encoding: 'utf8' }).trim()
    .split('\n').map(line => line.split(' ').map(Number));
}

// Per process: PID, start ticks, monotonic ns, CPU ns, energy nJ, footprint bytes, idle wakes.
// New probes append instructions and interrupt wakes. Keep older saved reports readable.
export function usage(samples) {
  const size = samples[0]?.length;
  if (samples.length < 2 || size < 2) throw new Error('need both host and helper counters');
  const width = samples[0][0].length;
  if (width !== 7 && width !== 9) throw new Error('unknown counter format');
  let previous, maxSampledBytes = 0, endBytes;
  for (const rows of samples) {
    const current = new Map();
    endBytes = 0;
    for (const row of rows) {
      const [pid, start, time, cpu, energy, bytes, wakes] = row;
      const prev = previous?.get(pid);
      if (row.length !== width || !row.every(n => Number.isSafeInteger(n) && n >= 0) ||
          !pid || !start || !time || !bytes || current.has(pid) ||
          (previous && (!prev || start !== prev[1] || time <= prev[2] ||
            cpu < prev[3] || energy < prev[4] || wakes < prev[6] ||
            (width === 9 && (row[7] < prev[7] || row[8] < prev[8])))))
        throw new Error('invalid process or counter reset');
      current.set(pid, row);
      endBytes += bytes;
    }
    if (current.size !== size) throw new Error('process tree changed');
    maxSampledBytes = Math.max(maxSampledBytes, endBytes);
    previous = current;
  }
  let cpuPercent = 0, powerMw = 0, idleWakesPerSecond = 0;
  let instructions = 0, interruptWakes = 0;
  for (const [pid, , time, cpu, energy, , wakes, retired, interrupts] of samples[0]) {
    const end = previous.get(pid);
    const ns = end[2] - time;
    if (width === 9) {
      instructions += end[7] - retired;
      interruptWakes += end[8] - interrupts;
    }
    cpuPercent += 100 * (end[3] - cpu) / ns;
    powerMw += 1000 * (end[4] - energy) / ns;
    idleWakesPerSecond += 1e9 * (end[6] - wakes) / ns;
  }
  if (![instructions, interruptWakes, maxSampledBytes].every(Number.isSafeInteger))
    throw new Error('process counter overflow');
  return { processes: size, cpuPercent, powerMw: powerMw || null, idleWakesPerSecond, maxSampledBytes, endBytes,
    ...(width === 9 && { instructions, interruptWakes }) };
}

export async function sampleIdle(socket, closed, sample) {
  // A connected inspector pings every 30 s even without DevTools commands.
  const detached = once(socket, 'close', { signal: AbortSignal.timeout(5000) });
  socket.close();
  await detached;
  await timers.setTimeout(Math.max(1000, 30000 - (performance.now() - closed)));
  const settleMs = performance.now() - closed;
  for (let i = 0; i <= 3; i++) {
    if (i) await timers.setTimeout(20000);
    sample();
  }
  return settleMs;
}
