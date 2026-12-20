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
