import { readFileSync } from 'node:fs';
import { playbackWindow } from './quality.mjs';
import { usage } from './usage.mjs';

export function plot(rows) {
  const { elapsedMs, initialDrops, totalCorrupt } = playbackWindow(rows);
  const measured = rows.some(r => r.resources !== undefined);
  if (measured && !rows.every(r => Array.isArray(r.resources))) throw new Error('partial resource data');
  const samples = rows.slice(1).map((row, i) => ({
    ...(measured && usage([rows[i].resources, row.resources])),
    drops: row.drops - rows[i].drops,
    x: +(600 * (row.wall - rows[0].wall) / elapsedMs).toFixed(2),
  }));
  function panel(top, title, unit, value) {
    const values = samples.map(value);
    if (!values.every(Number.isFinite)) return `<text x="24" y="${top}">${title} unavailable</text>`;
    const max = Math.max(...values);
    const steps = samples.map(({ x }, i) => `V${(64 - values[i] * 64 / (max || 1)).toFixed(2)}H${x}`).join('');
    return `<g transform="translate(24 ${top})">
  <text>${title}</text><text x="600" text-anchor="end">max ${max.toFixed(2)} ${unit}</text>
  <rect y="10" width="600" height="64" fill="#e7edf4"/>
  <path transform="translate(0 10)" d="M0 64${steps}" stroke="#086a77" stroke-width="2" fill="none"/>
</g>`;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" width="648" height="512" viewBox="0 0 648 512" font-family="system-ui,sans-serif" font-size="14" fill="#152843">
<rect width="648" height="512" fill="white"/>
<text x="24" y="26" font-weight="bold">Playback · ${samples.length} intervals · ${initialDrops} initial drops · ${totalCorrupt} corrupt</text>
${panel(56, 'CPU (one core = 100%)', '%', s => s.cpuPercent)}
${panel(164, 'Estimated process power', 'mW', s => s.powerMw)}
${panel(272, 'Sampled peak footprint', 'MiB', s => s.maxSampledBytes / 2 ** 20)}
${panel(380, 'Additional drops per interval', 'drops', s => s.drops)}
<text x="24" y="490">0 s</text>
<text x="324" y="490" text-anchor="middle">Time since first reading</text>
<text x="624" y="490" text-anchor="end">${(elapsedMs / 1000).toFixed(2)} s</text>
</svg>`;
}

if (import.meta.main) console.log(plot(JSON.parse(readFileSync(process.argv[2], 'utf8')).rows));
