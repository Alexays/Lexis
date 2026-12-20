function check(row, prev) {
  const { wall, t, frames, drops, corrupt } = row;
  if (![wall, t].every(Number.isFinite) || !(frames > 0) ||
      ![frames, drops, corrupt].every(n => Number.isInteger(n) && n >= 0 && n <= frames))
    throw new Error('invalid renderer snapshot');
  if (prev && (frames < prev.frames || drops < prev.drops || corrupt < prev.corrupt))
    throw new Error('renderer counters reset');
}

export function playbackWindow(rows) {
  if (rows.length < 2) throw new Error('need two renderer snapshots');
  for (const [i, row] of rows.entries()) {
    check(row, rows[i - 1]);
    const prev = rows[i - 1];
    if (prev && (row.wall <= prev.wall || row.t <= prev.t || row.frames <= prev.frames))
      throw new Error('playback stalled');
  }
  const delta = key => rows.at(-1)[key] - rows[0][key];
  return { elapsedMs: delta('wall'), advancedMs: delta('t') * 1000,
    frames: delta('frames'), drops: delta('drops'), corrupt: delta('corrupt'),
    initialDrops: rows[0].drops, initialCorrupt: rows[0].corrupt,
    totalDrops: rows.at(-1).drops, totalCorrupt: rows.at(-1).corrupt };
}

// Stitch returns the previous snapshot and requests a fresh one asynchronously.
export function snapshot(v) {
  if (!window.selectionOK() || v.error || v.paused || v.seeking || v.ended)
    throw new Error('invalid playback state');
  const q = v.getVideoPlaybackQuality();
  return { t: v.currentTime, wall: performance.now(), frames: q.totalVideoFrames,
    drops: q.droppedVideoFrames, corrupt: q.corruptedVideoFrames };
}

export async function freshSnapshot(read, wait) {
  // One response can already be in flight when the interval ends.
  let prev = await read();
  check(prev);
  let advances = 0;
  for (let i = 0; i < 50; i++) {
    await wait(100);
    const row = await read();
    check(row, prev);
    if (row.frames > prev.frames && ++advances === 2) return row;
    prev = row;
  }
  throw new Error('stale renderer counters');
}
