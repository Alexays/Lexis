export interface FrameReader {
  /** Draws the frame shown at `at` seconds, `width` pixels wide; one read at a time. */
  read(canvas: HTMLCanvasElement, at: number, width: number): Promise<void>;
  release(): void;
}

/** Draws what `video` shows, `width` pixels wide. */
export function drawFrame(canvas: HTMLCanvasElement, video: HTMLVideoElement, width: number) {
  canvas.width = width;
  canvas.height = Math.round((width * video.videoHeight) / video.videoWidth);
  canvas.getContext('2d')?.drawImage(video, 0, 0, canvas.width, canvas.height);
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
    async read(canvas, at, width) {
      if (video.readyState < HTMLMediaElement.HAVE_METADATA) await when('loadedmetadata');
      const seeked = when('seeked');
      video.currentTime = at;
      await seeked;
      drawFrame(canvas, video, width);
    },
    release() {
      video.removeAttribute('src');
      video.load();
    },
  };
}
