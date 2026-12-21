// Run from the repository root with Node 22+ and FFmpeg. See README.md.
import { sampleIdle, sampleUsage, usage } from './usage.mjs';
import { freshSnapshot, playbackWindow, snapshot } from './quality.mjs';
import { cacheModel, media, remux, requireMuted } from './remux.mjs';
import { playFrame, replacements, stableSelection, startPlayback, watchVisibility } from './play-frame.mjs';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as sleep } from 'node:timers/promises';

const [binary, ui, dir, mode, count = '200', file] = process.argv.slice(2);
const idle = mode === 'idle';
const steady = idle || mode === 'steady';
const scrub = mode === 'scrub';
const muted = steady || scrub || mode === 'muted';
const modes = file ? ['playing', 'muted', 'scrub', 'steady', 'idle'] : ['paused', 'playing', 'canvas', 'canvas-delayed'];
if (!modes.includes(mode) || !Number.isInteger(+count) || +count < 1 || +count > 238)
  throw new Error('usage: node benches/seek.mjs <lexis> <ui/dist> <new directory> paused|playing|canvas|canvas-delayed|muted|scrub|steady|idle [1..238] [clip.mkv]');
if (muted) requireMuted(ui);
if (idle && !process.env.LEXIS_USAGE) throw new Error('idle requires LEXIS_USAGE');
const out = resolve(dir);
const playing = mode !== 'paused';
const delayed = mode === 'canvas-delayed';
const canvas = mode === 'canvas' || delayed;
mkdirSync(out);
mkdirSync(out + '/media/Movies', { recursive: true });
if (process.env.LEXIS_MODEL) cacheModel(process.env.LEXIS_MODEL, out);
const clip = file && (steady ? media(file, out, muted) : remux(file, out, muted, process.env.LEXIS_PTS));
const source = { kind: clip ? 'matroska' : 'stripes', duration: clip?.duration ?? 8, ptsSource: clip?.ptsSource };
// Encode frame + 1 in eight vertical stripes. Black cannot pass as frame zero.
if (!clip) execFileSync('ffmpeg', ['-v', 'error', '-f', 'lavfi', '-i',
  'nullsrc=s=8x2:r=30:d=8,geq=lum=16+219*mod(floor((N+1)/pow(2\\,X))\\,2):cb=128:cr=128,scale=1920:1080:flags=neighbor,setsar=1',
  '-c:v', 'libx264', '-threads', '3', '-preset', 'veryfast', '-crf', '15', '-g', '60',
  '-sc_threshold', '0', '-bf', '3', '-movflags', '+faststart', out + '/media/Movies/Stripes (2026).mp4']);

const app = spawn(resolve(binary), ['--data-dir', out + '/data', '--ui-dir', resolve(ui),
  '--media-dir', out + '/media', '--devtools'], { stdio: ['ignore', 'pipe', 'ignore'] });
let ws, pending;
async function connect(url) {
  ws = new WebSocket(url);
  await once(ws, 'open', { signal: AbortSignal.timeout(5000) });
}
async function call(method, params) {
  const reply = once(ws, 'message', { signal: AbortSignal.timeout(idle && !rows.length ? 60000 : 15000) });
  ws.send(JSON.stringify({ id: 1, method, params }));
  const [event] = await reply;
  const { id, error, result } = JSON.parse(event.data);
  if (id !== 1 || error || result.exceptionDetails) throw new Error(method + ' failed');
  return result;
}
async function inspect(expression) {
  return (await call('Runtime.evaluate', { expression, returnByValue: true })).result.value;
}
async function evaluate(expression) {
  const value = await inspect(`window.stayedVisible && !window.stayedVisible() ? { hiddenRun: true } : (${expression})`);
  if (value?.hiddenRun) throw new Error('invalid measurement: playback window was hidden');
  return value;
}
async function until(expression) {
  for (let i = 0; i < 150; i++) {
    const value = await evaluate(expression);
    if (value) return value;
    await sleep(50);
  }
  throw new Error('timeout waiting for ' + expression);
}
async function indexed() {
  const expression = "fetch('/api/bootstrap').then(r => r.json()).then(b => b.scan_progress === null && b.pass_run.phase === 'done')";
  const { result } = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  return result.value === true;
}

const rows = [];
const afterClose = [];
try {
  const timeout = setTimeout(() => app.kill(), 20000).unref();
  for await (const line of createInterface({ input: app.stdout })) {
    if (!line.includes('"devtools"')) continue;
    await connect('ws://' + new URL(JSON.parse(line).devtools).searchParams.get('ws'));
    break;
  }
  clearTimeout(timeout);
  if (!ws) throw new Error('Lexis did not start DevTools');
  await until(`(() => { const b = document.querySelector('main button.card'); if (b) { b.click(); return true } })()`);
  await until(`(() => {
    const b = document.querySelector('button[data-focus-key="detail:play"]');
    if (!b || document.visibilityState !== 'visible') return false;
    window.stayedVisible = (${watchVisibility})(document);
    ${steady ? `(${startPlayback})(b)` : 'b.click()'};
    return true;
  })()`);
  await until(`(() => { const v = document.querySelector('video');
    if (!v?.currentSrc.startsWith('stitch-source:') || !(Math.abs(v.duration - ${source.duration}) <= .001) || !(v.currentTime >= .1)) return false;
    if (${muted}) {
      window.selected = v.audioTracks && [...v.audioTracks].find(track => track.enabled);
      window.selectionOK = () => (${stableSelection})(v, ${clip?.audioTracks ?? 0}, window.selected);
      if (!window.selectionOK()) return false;
    }
    window.clip = v;
    if (${steady}) return true;
    v.pause();
    if (!${canvas}) return true;
    const c = document.createElement('canvas');
    c.width = 8; c.height = 1;
    const g = c.getContext('2d');
    g.imageSmoothingEnabled = false;
    window.readFrame = () => {
      g.clearRect(0,0,8,1);
      g.drawImage(v, 0, 0, 8, 1);
      return g.getImageData(0,0,8,1).data.reduce((code,x,i) =>
        i % 4 === 0 && x > 127 ? code + (1 << (i / 4)) : code, 0) - 1;
    }; return true })()`);
  if (muted) {
    source.audioTracks = clip.audioTracks;
    source.selected = await evaluate('[...window.clip.audioTracks].indexOf(window.selected)');
  }
  if (steady) {
    const read = `(${snapshot})(window.clip)`;
    await until(read + '.frames > 0');
    for (let i = 0; i <= +count; i++) {
      if (i) await sleep(5000);
      const row = await freshSnapshot(() => evaluate(read), sleep);
      if (process.env.LEXIS_USAGE) row.resources = sampleUsage(process.env.LEXIS_USAGE, app.pid);
      rows.push(row);
    }
    const startup = await until('window.startVideo === window.clip && window.startup');
    if (!(Number.isFinite(startup.callbackMs) && startup.callbackMs > 0 && Number.isFinite(startup.pts)
      && Number.isInteger(startup.presentedFrames) && startup.presentedFrames > 0))
      throw new Error('invalid startup callback');
    source.startup = startup;
    if (idle) {
      await evaluate(`document.querySelector('.hud .rounds > button:last-of-type').click()`);
      await until(`!document.querySelector('video') && !!document.querySelector('button[data-focus-key="detail:play"]')`);
      const released = await evaluate(`(() => {
        const v = window.clip;
        delete window.clip;
        delete window.startVideo;
        delete window.selected;
        delete window.selectionOK;
        return !v.isConnected && !v.hasAttribute('src') && v.networkState === 0 && v.readyState === 0;
      })()`);
      if (!released) throw new Error('detached video retained its source');
      const closed = performance.now();
      while (!await indexed()) {
        if (performance.now() - closed > 120000) throw new Error('library not indexed after close');
        await sleep(500);
      }
      source.settleMs = await sampleIdle(ws, closed, () => {
        afterClose.push(sampleUsage(process.env.LEXIS_USAGE, app.pid));
      });
      await connect(ws.url);
      if (!await indexed()) throw new Error('indexing at end of measurement');
      if (!await evaluate(`!document.querySelector('video') && !!document.querySelector('button[data-focus-key="detail:play"]')`))
        throw new Error('left the detail page during idle measurement');
    }
  } else for (let i = 0; i < +count; i++) {
    const preview = [];
    if (scrub) {
      for (let j = 0; j < 3; j++) {
        const { target } = clip.next();
        await evaluate(`(() => {
          const v = window.clip;
          if (!v.paused || v.error || !window.selectionOK()) throw new Error('invalid preview state');
          if (${j}) window.interrupted.push(v.seeking); else window.interrupted = [];
          v.currentTime = ${target};
          return true;
        })()`);
        preview.push(target);
        await sleep(12);
      }
    }
    const stripe = 1 + (i * 103 + 47) % 238;
    const { frame, target, pts } = clip ? clip.next() : { frame: stripe, target: (stripe + .25) / 30 };
    await evaluate(`(() => {
      const v = window.clip;
      window.sample = null;
      ${scrub ? 'window.interrupted.push(v.seeking);' : ''}
      const start = performance.now();
      const record = time => {
        const ms = performance.now() - start;
        if (v.paused === ${playing} || v.seeking || v.ended || v.error) {
          return 'invalid playback state';
        }
        if (${muted} && !window.selectionOK()) return 'unexpected audio selection';
        // Cross a 30 fps frame boundary without leaving the callback or timing the delay.
        ${delayed ? 'while (performance.now() - start - ms < 40) {}' : ''}
        const pixels = ${canvas} ? window.readFrame() : null;
        return { ms, time, pixels${scrub ? ', interrupted: window.interrupted' : ''} };
      };
      if (!${playing}) v.addEventListener('seeked', () => window.sample = record(v.currentTime), { once: true });
      v.currentTime = ${target};
      if (${playing}) {
        (${playFrame})(v, record).then(sample => window.sample = sample,
          error => window.sample = 'playback failed ' + error.name);
      }
    })()`);
    pending = { frame, target, pts, ...(scrub && { preview }) };
    if (!playing) await sleep(250);
    const sample = await until(`window.clip.error ? 'media error ' + window.clip.error.code : typeof window.sample === 'string' ? window.sample :
      window.clip.paused && !window.clip.seeking && window.sample`);
    if (typeof sample === 'string') throw new Error(sample + ' at frame ' + frame);
    if (!Number.isFinite(sample.ms) || sample.ms < 0) throw new Error('invalid timing at frame ' + frame);
    if (!playing) {
      const { data } = await call('Page.captureScreenshot', { format: 'png' });
      writeFileSync(out + '/' + i + '.png', Buffer.from(data, 'base64'));
    }
    rows.push({ ...pending, ...sample });
    pending = undefined;
  }
  if (!await evaluate('window.stayedVisible?.()')) throw new Error('lost playback document');
} catch (error) {
  const state = ws?.readyState === WebSocket.OPEN ? await inspect(`(() => {
    const v = window.clip || document.querySelector('video');
    return v && { visibleThroughout: window.stayedVisible?.(), muted: v.muted, audioTracks: v.audioTracks?.length, duration: v.duration,
      paused: v.paused, time: v.currentTime, seeking: v.seeking, ready: v.readyState,
      error: v.error?.code, sample: window.sample };
  })()`).catch(() => null) : null;
  writeFileSync(out + '/partial.json', JSON.stringify({ source, rows, pending, state, ...(idle && { afterClose }) }));
  throw error;
} finally {
  ws?.close();
  app.kill();
}
if (!playing) {
  const pixels = execFileSync('ffmpeg', ['-v', 'error', '-i', out + '/%d.png',
    '-vf', 'scale=8:1:flags=neighbor,format=gray', '-f', 'rawvideo', '-']);
  if (pixels.length !== rows.length * 8) throw new Error('missing screenshots');
  for (const [i, row] of rows.entries()) {
    const stripe = pixels.subarray(i * 8, i * 8 + 8);
    row.pixels = stripe.reduce((code, x, bit) => code + ((x > 127) << bit), 0) - 1;
  }
}
function seekSummary() {
  const timings = rows.map(r => r.ms).sort((a, b) => a - b);
  const mid = Math.floor(rows.length / 2);
  return { count: rows.length, medianMs: (timings[mid] + timings[rows.length - 1 - mid]) / 2,
    p95Ms: timings[Math.ceil(.95 * rows.length) - 1],
    wrongTime: rows.filter(r => !Number.isFinite(r.time) || (clip ?
      Math.abs(r.time - r.pts) >= .0005 : Math.floor(r.time * 30 + 1e-6) !== r.frame)).length,
    wrongPixels: playing && !canvas ? null : rows.filter(r => r.pixels !== r.frame).length };
}

const summary = { source, mode, ...(steady ? playbackWindow(rows) : seekSummary()) };
if (scrub) Object.assign(summary, replacements(rows));
if (steady && process.env.LEXIS_USAGE) summary.resources = usage(rows.map(r => r.resources));
if (idle) summary.afterClose = usage(afterClose);
writeFileSync(out + '/report.json', JSON.stringify({ summary, rows, ...(idle && { afterClose }) }, null, 2));
console.log(summary);
if (scrub && !summary.finalReplaced) throw new Error('no timed seek replaced a pending preview');
if (steady ? summary.totalDrops || summary.totalCorrupt : summary.wrongTime || summary.wrongPixels)
  process.exitCode = 1;
