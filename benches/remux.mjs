import { execFileSync } from 'node:child_process';
import { hash } from 'node:crypto';
import { constants, cpSync, existsSync, linkSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

// Node can fall back to copying the full model even on APFS.
export function cacheModel(model, out) {
  const cache = out + '/data/cache';
  mkdirSync(cache, { recursive: true });
  if (process.platform === 'darwin') execFileSync('/bin/cp', ['-cR', resolve(model), cache + '/model']);
  else cpSync(model, cache + '/model', { recursive: true, mode: constants.COPYFILE_FICLONE });
}

export function requireMuted(ui) {
  if (!existsSync(resolve(ui, '.muted'))) throw new Error('audio bench requires a muted UI from node ui/bench.mjs');
}

export function media(input, output, muted = false) {
  const file = resolve(input);
  const probe = (...args) => execFileSync('ffprobe', ['-v', 'error', ...args, file],
    { encoding: 'utf8', maxBuffer: 16 << 20 });
  const { streams, format } = JSON.parse(probe('-show_entries', 'stream=codec_type:format=format_name,duration', '-of', 'json'));
  if (!format.format_name.split(',').includes('matroska')) throw new Error('need Matroska');
  const duration = Number(format.duration);
  if (!(duration > 0) || !Number.isFinite(duration) ||
      streams.filter(s => s.codec_type === 'video').length !== 1)
    throw new Error('need one video stream, finite duration');
  const audioTracks = streams.filter(s => s.codec_type === 'audio').length;
  if (muted !== (audioTracks > 0)) throw new Error(muted ? 'need an audio track' : 'need no audio');
  linkSync(file, output + '/media/Movies/HDR Probe (2026).mkv');
  return { duration, audioTracks, probe };
}

// Creating the library hard link changes ctime on every run.
function identity(input) {
  const { dev, ino, size, mtimeNs, birthtimeNs } = statSync(input, { bigint: true });
  return [dev, ino, size, mtimeNs, birthtimeNs].join('/');
}

// Use the same sequence as Stitch's bench/media/remux.html. Packet order
// is decode order, so sort the PTS before finding the frame at a target.
export function remux(input, output, muted = false, timestamps) {
  const id = identity(input);
  const { duration, audioTracks, probe } = media(input, output, muted);
  const checksum = times => hash('sha256', JSON.stringify([id, duration, times]));
  let times;
  if (timestamps) {
    const saved = JSON.parse(readFileSync(timestamps, 'utf8'));
    if (saved.id !== id || saved.duration !== duration) throw new Error('timestamps for a different clip');
    times = saved.times;
    if (checksum(times) !== saved.checksum) throw new Error('damaged timestamps');
  } else {
    times = probe('-select_streams', 'v:0', '-show_entries', 'packet=pts_time', '-of', 'csv=p=0')
      .trim().split('\n').map(Number).sort((a, b) => a - b);
  }
  if (identity(input) !== id) throw new Error('clip changed during probe');
  if (!Array.isArray(times) || times.length < 2 || !times.every(Number.isFinite) || times[0] !== 0 ||
      times.some((t, i) => i && t <= times[i - 1])) throw new Error('need distinct PTS starting at zero');
  if (times.at(-1) < .95 * duration) throw new Error('video ends before the seek range');
  if (!timestamps) {
    const data = { id, duration, times, checksum: checksum(times) };
    writeFileSync(output + '/timestamps.json', JSON.stringify(data), { flag: 'wx' });
  }
  let seed = 12345;
  return { duration, audioTracks, ptsSource: timestamps ? 'saved' : 'ffprobe', next() {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    const target = (.05 + .9 * seed / 2147483648) * duration;
    const frame = times.findLastIndex(time => time <= target);
    return { frame, target, pts: times[frame] };
  } };
}
