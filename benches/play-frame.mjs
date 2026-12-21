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

// Install before the click so the first frame cannot slip between driver polls.
export function startPlayback(button, page = window) {
  const observer = new page.MutationObserver(() => {
    const video = page.document.querySelector('video');
    if (!video) return;
    observer.disconnect();
    page.startVideo = video;
    video.requestVideoFrameCallback((_, { mediaTime, presentedFrames }) => {
      page.startup = { callbackMs: page.performance.now() - start, pts: mediaTime, presentedFrames };
    });
  });
  observer.observe(page.document, { childList: true, subtree: true });
  const start = page.performance.now();
  button.click();
}

// Hidden pages can advance playback without delivering frame callbacks.
export function watchVisibility(doc) {
  let visible = doc.visibilityState === 'visible';
  doc.addEventListener('visibilitychange', () => { visible &&= doc.visibilityState === 'visible'; });
  return () => visible && doc.visibilityState === 'visible';
}

export function replacements(rows) {
  return {
    replaced: rows.flatMap(row => row.interrupted).filter(Boolean).length,
    finalReplaced: rows.filter(row => row.interrupted.at(-1)).length,
  };
}
