/** Frames kept at once; a card that comes back into view decodes again. */
const KEPT = 24;

/**
 * Gives each card in view (`data-chapter` indexes `starts`, in seconds) the frame its chapter starts
 * on, decoded one seek at a time by a muted helper video; the returned release frees it all.
 */
export function chapterFrames(
  rail: HTMLElement,
  src: string,
  starts: number[],
  onFrame: (index: number, url: string | null) => void,
): () => void {
  const video = document.createElement('video');
  video.muted = true;
  video.preload = 'auto';
  video.src = src;
  const canvas = document.createElement('canvas');
  // insertion order is age: the oldest frame out of view goes first
  const urls = new Map<number, string>();
  const inView = new Set<number>();
  let busy = false;
  let done = false;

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

  async function grab(at: number, width: number): Promise<string> {
    if (video.readyState < HTMLMediaElement.HAVE_METADATA) await when('loadedmetadata');
    const seeked = when('seeked');
    video.currentTime = at;
    await seeked;
    canvas.width = width;
    canvas.height = Math.round((width * video.videoHeight) / video.videoWidth);
    canvas.getContext('2d')?.drawImage(video, 0, 0, canvas.width, canvas.height);
    const blob = await new Promise<Blob | null>((r) => canvas.toBlob(r, 'image/jpeg', 0.8));
    if (!blob) throw new Error('no frame');
    return URL.createObjectURL(blob);
  }

  async function next() {
    if (busy || done) return;
    const index = [...inView].sort((a, b) => a - b).find((i) => !urls.has(i));
    if (index === undefined) return;
    const card = rail.querySelector<HTMLElement>(`[data-chapter="${index}"]`);
    busy = true;
    try {
      const url = await grab(starts[index], Math.round((card?.offsetWidth ?? 320) * Math.min(devicePixelRatio, 2)));
      if (done) return URL.revokeObjectURL(url);
      urls.set(index, url);
      onFrame(index, url);
      for (const [old, oldUrl] of urls) {
        if (urls.size <= KEPT) break;
        if (inView.has(old)) continue;
        URL.revokeObjectURL(oldUrl);
        urls.delete(old);
        onFrame(old, null);
      }
    } catch {
      // a source the helper cannot decode or draw leaves the cards plain
      return release();
    } finally {
      busy = false;
    }
    void next();
  }

  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        const index = Number((entry.target as HTMLElement).dataset.chapter);
        if (entry.isIntersecting) inView.add(index);
        else inView.delete(index);
      }
      void next();
    },
    { root: rail },
  );
  for (const card of rail.querySelectorAll('[data-chapter]')) observer.observe(card);

  function release() {
    if (done) return;
    done = true;
    observer.disconnect();
    video.removeAttribute('src');
    video.load();
    for (const [index, url] of urls) {
      URL.revokeObjectURL(url);
      onFrame(index, null);
    }
    urls.clear();
  }

  return release;
}
