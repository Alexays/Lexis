export interface FrameReader {
  /** Draws the frame shown at `at` seconds, or a key frame near it when `fast`, `width` pixels wide, and answers its
   *  time; one read at a time. */
  read(canvas: HTMLCanvasElement, at: number, width: number, fast: boolean): Promise<number>;
  release(): void;
}

/** Frames of a film beside its playback, decoded one seek at a time by a muted helper video. */
export function frameReader(src: string): FrameReader {
  const video = document.createElement('video');
  video.muted = true;
  // 'auto' has the engine fill its whole window with film nobody plays
  video.preload = 'metadata';
  video.src = src;

  const when = (name: string) =>
    new Promise<void>((resolve, reject) => {
      const stop = new AbortController();
      const settle = (fn: () => void) => () => {
        stop.abort();
        fn();
      };
      video.addEventListener(name, settle(resolve), { signal: stop.signal });
      video.addEventListener('error', settle(() => reject(video.error)), { signal: stop.signal });
    });

  return {
    async read(canvas, at, width, fast) {
      if (video.readyState < HTMLMediaElement.HAVE_METADATA) await when('loadedmetadata');
      const seeked = when('seeked');
      if (fast && 'fastSeek' in video) video.fastSeek(at);
      else video.currentTime = at;
      await seeked;
      canvas.width = width;
      canvas.height = Math.round((width * video.videoHeight) / video.videoWidth);
      canvas.getContext('2d')?.drawImage(video, 0, 0, canvas.width, canvas.height);
      return video.currentTime;
    },
    release() {
      video.removeAttribute('src');
      video.load();
    },
  };
}
