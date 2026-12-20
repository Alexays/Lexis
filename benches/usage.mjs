import { execFileSync } from 'node:child_process';

export function sampleUsage(program, pid) {
  return execFileSync(program, [String(pid)], { encoding: 'utf8' }).trim()
    .split('\n').map(line => line.split(' ').map(Number));
}

// Per process: PID, start ticks, monotonic ns, CPU ns, energy nJ, footprint bytes, idle wakes.
export function usage(samples) {
  const size = samples[0]?.length;
  if (samples.length < 2 || size < 2) throw new Error('need both host and helper counters');
  let previous, maxSampledBytes = 0, endBytes;
  for (const rows of samples) {
    const current = new Map();
    endBytes = 0;
    for (const row of rows) {
      const [pid, start, time, cpu, energy, bytes, wakes] = row;
      const prev = previous?.get(pid);
      if (row.length !== 7 || !row.every(n => Number.isSafeInteger(n) && n >= 0) ||
          !pid || !start || !time || !bytes || current.has(pid) ||
          (previous && (!prev || start !== prev[1] || time <= prev[2] ||
            cpu < prev[3] || energy < prev[4] || wakes < prev[6])))
        throw new Error('invalid process or counter reset');
      current.set(pid, row);
      endBytes += bytes;
    }
    if (current.size !== size) throw new Error('process tree changed');
    maxSampledBytes = Math.max(maxSampledBytes, endBytes);
    previous = current;
  }
  let cpuPercent = 0, powerMw = 0, idleWakesPerSecond = 0;
  for (const [pid, , time, cpu, energy, , wakes] of samples[0]) {
    const end = previous.get(pid);
    const ns = end[2] - time;
    cpuPercent += 100 * (end[3] - cpu) / ns;
    powerMw += 1000 * (end[4] - energy) / ns;
    idleWakesPerSecond += 1e9 * (end[6] - wakes) / ns;
  }
  return { processes: size, cpuPercent, powerMw: powerMw || null, idleWakesPerSecond, maxSampledBytes, endBytes };
}
