// Serialized into the page by the seek driver. Keep this function self-contained.
export async function playFrame(video, record) {
  const frame = new Promise((resolve, reject) => {
    video.requestVideoFrameCallback((_, meta) => {
      try { resolve(record(meta.mediaTime)); }
      catch (error) { reject(error); }
    });
  });
  // Pausing from the callback can abort a still-pending play promise.
  const [sample] = await Promise.all([frame, video.play()]);
  video.pause();
  return sample;
}

// Serialized into the page alongside playFrame.
export function stableSelection(video, count, selected) {
  if (!video.muted || video.audioTracks?.length !== count) return false;
  const active = [...video.audioTracks].filter(track => track.enabled);
  return active.length === 1 && active[0] === selected;
}
