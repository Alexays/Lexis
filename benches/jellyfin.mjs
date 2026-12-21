// node benches/jellyfin.mjs <lexis> <muted ui/dist> <new directory> <clip.mkv> <cached model directory> [steady|stall]
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createReadStream, mkdirSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { pipeline } from 'node:stream';
import { setTimeout as sleep } from 'node:timers/promises';
import { cacheModel, remux, requireMuted } from './remux.mjs';
import { playFrame, stableSelection } from './play-frame.mjs';

const [binary, ui, dir, file, model, mode] = process.argv.slice(2);
if (!model) throw new Error('need Lexis, muted UI, new directory, Matroska clip and cached model');
requireMuted(ui);
if (mode !== undefined && !['steady', 'stall'].includes(mode)) throw new Error('expected steady or stall');
const out = resolve(dir);
mkdirSync(out);
// remux also creates a local library link. Never expose that directory to Lexis.
mkdirSync(out + '/media/Movies', { recursive: true });
const clip = remux(file, out, true, process.env.LEXIS_PTS);
const size = statSync(file).size;
const series = { Id: 'show', Name: 'Relay Nine', Type: 'Series' };
const episode = { Id: 'ep', Name: 'Signal', Type: 'Episode', SeriesId: series.Id, SeriesName: series.Name,
  ParentIndexNumber: 1, IndexNumber: 1, RunTimeTicks: Math.round(clip.duration * 1e7),
  MediaSources: [{ Id: 'source', Size: size }] };
const ranges = [];
const clients = new Set();
const delayed = [];
let lastEnd, lastSize;
const token = 'bench-access-781';
let exposed = false;
const catalogue = Promise.withResolvers();
const server = createServer(async (req, res) => {
  exposed ||= decodeURIComponent(req.url).includes(token);
  const { pathname, searchParams } = new URL(req.url, 'http://127.0.0.1');
  const json = body => res.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify(body));
  req.resume();
  if (pathname === '/Users/AuthenticateByName' && req.method === 'POST')
    return json({ AccessToken: token, ServerId: 'local', ServerName: 'Local', User: { Id: 'viewer' } });
  if (req.headers['x-emby-token'] !== token) return res.writeHead(401).end();
  if (pathname === '/Users/viewer/Views')
    return json({ Items: [{ Id: 'shows', Name: 'Shows', CollectionType: 'tvshows' }] });
  if (pathname === '/Users/viewer/Items') {
    await catalogue.promise;
    const Items = [series, episode].filter(i => i.Type === searchParams.get('IncludeItemTypes'));
    return json({ Items, TotalRecordCount: Items.length });
  }
  if (pathname.startsWith('/Users/viewer/PlayingItems/')) return res.writeHead(204).end();
  if (req.url !== '/Videos/ep/stream?static=true&mediaSourceId=source') return res.writeHead(404).end();
  const match = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range);
  const start = Number(match?.[1]), end = Math.min(Number(match?.[2] || size - 1), size - 1);
  if (!(start <= end)) return res.writeHead(416).end();
  const length = end - start + 1;
  const stall = mode === 'stall' && length === 2 ** 21 && lastSize === length && lastEnd + 1 === start;
  lastEnd = end;
  lastSize = length;
  const index = ranges.push(start) - 1;
  if (mode) clients.add(req.socket);
  if (mode) await sleep(10);
  if (res.destroyed) return;
  res.writeHead(206, { 'Content-Type': 'video/x-matroska', 'Content-Length': end - start + 1,
    'Content-Range': `bytes ${start}-${end}/${size}` });
  const stream = createReadStream(file, { start, end });
  if (!stall) return pipeline(stream, res, () => {});
  pipeline(stream, async function* (chunks) {
    let remaining = length;
    for await (const chunk of chunks) {
      remaining -= chunk.length;
      if (remaining) yield chunk;
      else {
        yield chunk.subarray(0, -1);
        delayed.push(index);
        await sleep(350);
        yield chunk.subarray(-1);
      }
    }
  }, res, () => {});
});

cacheModel(model, out);
writeFileSync(out + '/data/store.json', JSON.stringify({ 'lexis.windowed': '01' }));
server.listen(0, '127.0.0.1');
await once(server, 'listening');
const app = spawn(resolve(binary), ['--data-dir', out + '/data', '--ui-dir', resolve(ui), '--devtools'],
  { stdio: ['ignore', 'pipe', 'ignore'] });
let ws;
async function evaluate(expression) {
  const reply = once(ws, 'message', { signal: AbortSignal.timeout(15000) });
  ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, returnByValue: true } }));
  const [event] = await reply;
  const { id, error, result } = JSON.parse(event.data);
  if (id !== 1 || error || result.exceptionDetails) throw new Error('evaluation failed');
  return result.result.value;
}
async function until(expression) {
  for (let i = 0; i < 150; i++) {
    const value = await evaluate(expression);
    if (value) return value;
    await sleep(50);
  }
  throw new Error('timeout waiting for ' + expression);
}
const click = selector => until(`(() => { const b = document.querySelector('${selector}');
  if (b && !b.disabled) { b.click(); return true } })()`);
try {
  const timeout = setTimeout(() => app.kill(), 20000).unref();
  for await (const line of createInterface({ input: app.stdout })) {
    if (!line.includes('"devtools"')) continue;
    ws = new WebSocket('ws://' + new URL(JSON.parse(line).devtools).searchParams.get('ws'));
    await once(ws, 'open', { signal: AbortSignal.timeout(5000) });
    break;
  }
  clearTimeout(timeout);
  if (!ws) throw new Error('Lexis did not start DevTools');
  await click('nav button:last-child');
  await click('.pane-head button');
  await click('.kinds button:nth-child(2)');
  await until(`(() => {
    const inputs = document.querySelectorAll('.jf-form input');
    if (!inputs.length) return false;
    ['http://127.0.0.1:${server.address().port}', 'viewer', 'fixture'].forEach((value,i) => {
      inputs[i].value = value;
      inputs[i].dispatchEvent(new Event('input', { bubbles: true }));
    });
    return true;
  })()`);
  await click('.jf-form button');
  await until(`!!document.querySelector('.source-name')`);
  await click('nav button:nth-child(4)');
  // Force a late catalogue response. Stay on the same tab until the first card arrives.
  await until(`!!document.querySelector('.library-screen .empty-box')`);
  const released = performance.now();
  catalogue.resolve();
  await click('main button.card');
  const catalogueMs = performance.now() - released;
  await until(`(() => {
    const play = document.querySelector('button[data-focus-key="detail:play"]');
    if (!play || play.disabled) return false;
    const observer = new MutationObserver(() => {
      const v = document.querySelector('video');
      if (!v) return;
      observer.disconnect();
      const before = v.getVideoPlaybackQuality().totalVideoFrames;
      v.requestVideoFrameCallback((_, meta) => {
        window.first = { ms: performance.now() - start, before, pts: meta.mediaTime,
          count: meta.presentedFrames, src: v.currentSrc.startsWith('stitch-source:') &&
            !decodeURIComponent(v.currentSrc).includes('${token}'), muted: v.muted };
      });
    });
    observer.observe(document.body, { childList: true, subtree: true });
    const start = performance.now();
    play.click();
    return true;
  })()`);
  const first = await until('window.first');
  if (!first.src || !first.muted || first.before !== 0 || first.count !== 1 || first.pts !== 0 ||
      !Number.isFinite(first.ms)) throw new Error('invalid first callback ' + JSON.stringify(first));
  const start = await until(`(() => {
    const v = document.querySelector('video');
    if (!v || v.paused || !(v.currentTime >= .1) || !v.videoWidth) return false;
    if (!v.audioTracks) return 'host missing audioTracks';
    const selected = [...v.audioTracks].find(t => t.enabled);
    window.valid = () => v.currentSrc.startsWith('stitch-source:') && !v.error && !v.ended && !v.seeking &&
      !v.paused && (${stableSelection})(v, ${clip.audioTracks}, selected);
    if (!valid() || !(Math.abs(v.duration - ${clip.duration}) <= .001)) return false;
    window.clip = v; v.pause(); return v.currentTime;
  })()`);
  if (typeof start === 'string') throw new Error(start);
  if (!ranges.includes(0)) throw new Error('missing episode stream');
  const rows = [];
  for (let i = 0; i < (mode ? 12 : 3); i++) {
    const { frame, target, pts } = clip.next();
    const rangeIndex = ranges.length;
    await evaluate(`(() => {
      window.sample = null;
      const t = performance.now();
      clip.currentTime = ${target};
      (${playFrame})(clip, time => valid() ? { time, ms: performance.now() - t } : 'invalid')
        .then(s => window.sample = s, () => window.sample = 'failed');
    })()`);
    const sample = await until('window.sample');
    if (!Number.isFinite(sample.ms) || !(Math.abs(sample.time - pts) < .0005))
      throw new Error('wrong episode frame ' + frame + ' ' + JSON.stringify(sample));
    rows.push({ frame, target, pts, rangeIndex, ...sample });
  }
  if (exposed) throw new Error('fixture token appeared in a request URL');
  const report = { ptsSource: clip.ptsSource, catalogueMs, first, start, ranges, rows };
  if (mode === 'stall' && !delayed.some(i => i >= rows[0].rangeIndex))
    throw new Error('no stalled range requested during seeks, use a longer clip');
  if (mode) Object.assign(report, { mode, delayed, connections: clients.size });
  writeFileSync(out + '/report.json', JSON.stringify(report, null, 2));
  console.log(report);
} finally {
  ws?.close();
  app.kill();
  server.close();
  server.closeAllConnections();
}
