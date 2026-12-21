import assert from 'node:assert/strict';
import test from 'node:test';
import { playFrame, replacements, stableSelection, startPlayback, watchVisibility } from './play-frame.mjs';

for (const first of ['frame', 'play']) {
  test(`pause after playback starts and the first frame arrives (${first} first)`, async () => {
    const started = Promise.withResolvers();
    const events = [];
    let deliver;
    const video = {
      requestVideoFrameCallback(callback) { deliver = () => callback(0, { mediaTime: 3 }); },
      play() { return started.promise; },
      pause() {
        events.push('pause');
        started.reject(new Error('interrupted by pause'));
      }
    };
    const done = playFrame(video, time => { events.push(time); return time; });
    const play = () => { events.push('play'); started.resolve(); };
    if (first === 'frame') { deliver(); await Promise.resolve(); play(); }
    else { play(); await Promise.resolve(); deliver(); }
    assert.equal(await done, 3);
    assert.deepEqual(events, first === 'frame' ? [3, 'play', 'pause'] : ['play', 3, 'pause']);
  });
}

test('a rejected play cannot yield a valid sample', async () => {
  const video = {
    requestVideoFrameCallback(callback) { callback(0, { mediaTime: 3 }); },
    play() { return Promise.reject(new Error('play failed')); },
    pause() { assert.fail('play never started'); }
  };
  await assert.rejects(playFrame(video, time => time), /play failed/);
});

test('muted seeks keep exactly the same track selected and all tracks available', () => {
  const selected = { enabled: true };
  const other = { enabled: false };
  const video = { muted: true, audioTracks: [other, selected] };
  assert.ok(stableSelection(video, 2, selected));
  other.enabled = true;
  assert.ok(!stableSelection(video, 2, selected));
  other.enabled = false;
  assert.ok(!stableSelection(video, 3, selected));
  assert.ok(!stableSelection(video, 2, { enabled: true }));
  video.muted = false;
  assert.ok(!stableSelection(video, 2, selected));
});

test('startup includes the click and waits for the first callback of the inserted video', () => {
  let notify, deliver, disconnected = 0, time = 10, video;
  const page = {
    performance: { now: () => time },
    MutationObserver: class {
      constructor(fn) { notify = fn; }
      observe(target, options) {
        assert.equal(target, page.document);
        assert.ok(options.childList && options.subtree);
      }
      disconnect() { disconnected++; }
    },
    document: { querySelector: () => video },
  };
  const button = { click() {
    time += 80;
    notify();
    video = { requestVideoFrameCallback(fn) { deliver = fn; } };
    notify();
  } };
  startPlayback(button, page);
  assert.equal(disconnected, 1);
  assert.equal(page.startup, undefined);
  time += 60;
  deliver(100, { mediaTime: 0.042, presentedFrames: 2 });
  assert.equal(page.startVideo, video);
  assert.deepEqual(page.startup, { callbackMs: 140, pts: 0.042, presentedFrames: 2 });
});

test('a hidden window invalidates playback even between measurements', () => {
  const doc = new EventTarget();
  doc.visibilityState = 'visible';
  const visible = watchVisibility(doc);
  assert.equal(visible(), true);
  doc.visibilityState = 'hidden';
  doc.dispatchEvent(new Event('visibilitychange'));
  const startedHidden = watchVisibility(doc);
  doc.visibilityState = 'visible';
  doc.dispatchEvent(new Event('visibilitychange'));
  assert.equal(visible(), false);
  assert.equal(startedHidden(), false);
});

test('scrubbing distinguishes interrupted previews from the timed replacement', () => {
  assert.deepEqual(replacements([{ interrupted: [true, false, false] }]), { replaced: 1, finalReplaced: 0 });
  assert.deepEqual(replacements([{ interrupted: [false, false, true] }]), { replaced: 1, finalReplaced: 1 });
});
