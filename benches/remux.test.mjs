import assert from 'node:assert/strict';
import test from 'node:test';
import { execFileSync } from 'node:child_process';
import { appendFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { remux } from './remux.mjs';

test('reject other containers and compute display order with and without Matroska audio', t => {
  const dir = mkdtempSync(tmpdir() + '/remux-');
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(dir + '/media/Movies', { recursive: true });
  const ffmpeg = (...args) => execFileSync('ffmpeg', ['-v', 'error', ...args]);
  const mp4 = dir + '/test.mp4';
  const mkv = dir + '/test.mkv';
  ffmpeg('-f', 'lavfi', '-i', 'testsrc2=s=64x48:r=25:d=2', '-c:v', 'libx264', '-bf', '3', mp4);
  assert.throws(() => remux(mp4, dir), /Matroska/);
  ffmpeg('-i', mp4, '-f', 'lavfi', '-i', 'anullsrc=d=2', '-c:v', 'copy', '-c:a', 'pcm_s16le', dir + '/sound.mkv');
  assert.throws(() => remux(dir + '/sound.mkv', dir), /no audio/);
  ffmpeg('-i', mp4, '-c', 'copy', mkv);
  const other = dir + '/muted';
  mkdirSync(other + '/media/Movies', { recursive: true });
  const muted = remux(dir + '/sound.mkv', other, true);
  assert.equal(muted.audioTracks, 1);
  assert.throws(() => remux(mkv, dir, true), /audio track/);
  const clip = remux(mkv, dir);
  assert.equal(clip.duration, 2);
  const replay = name => {
    const out = dir + '/' + name;
    mkdirSync(out + '/media/Movies', { recursive: true });
    return remux(mkv, out, false, dir + '/timestamps.json');
  };
  const cached = replay('replay');
  assert.equal(cached.ptsSource, 'saved');
  assert.equal(clip.ptsSource, 'ffprobe');
  for (let i = 0; i < 238; i++) {
    const { frame, pts, target } = clip.next();
    assert.deepEqual(cached.next(), { frame, pts, target });
    assert.deepEqual(muted.next(), { frame, pts, target });
    assert.equal(frame, Math.floor(target * 25));
    assert.equal(pts, frame / 25);
  }
  const path = dir + '/timestamps.json';
  const original = readFileSync(path, 'utf8');
  const edited = JSON.parse(original);
  edited.times.splice(1, 1);
  writeFileSync(path, JSON.stringify(edited));
  assert.throws(() => replay('damaged'), /damaged timestamps/);
  writeFileSync(path, original);
  appendFileSync(mkv, 'changed');
  assert.throws(() => replay('stale'), /different clip/);
});
