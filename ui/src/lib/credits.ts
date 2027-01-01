import { frameReader } from './frameReader.ts';

/** Wide enough for the small lines of a roll to read as text. */
const WIDTH = 960;
/** The pictures of the first pass. */
const PICTURES = 45;

interface Ways {
  /** The lines of text a picture shows, its subtitles left out. */
  lines(picture: Blob): Promise<number>;
  /** Awaited before each read, which shares the film's source: it holds them, or ends them by failing. */
  turn(): Promise<void>;
}

/** Where a film's end credits begin, read off its own pictures from `from` to `to` seconds; null when they show none. */
export async function findCredits(src: string, from: number, to: number, { lines, turn }: Ways): Promise<number | null> {
  const reader = frameReader(src);
  const canvas = document.createElement('canvas');
  const small = Object.assign(document.createElement('canvas'), { width: 16, height: 9 });
  const light = small.getContext('2d', { willReadFrequently: true })!;

  function dark(): boolean {
    light.drawImage(canvas, 0, 0, 16, 9);
    const { data } = light.getImageData(0, 0, 16, 9);
    let sum = 0;
    for (let i = 1; i < data.length; i += 4) sum += data[i];
    return sum < 16 * 9 * 30;
  }

  // three lines are a roll, one on black is a card
  async function look(near: number): Promise<{ at: number; credits: boolean }> {
    await turn();
    const at = await reader.read(canvas, near, WIDTH, true);
    const picture = await new Promise<Blob | null>((done) => canvas.toBlob(done, 'image/jpeg', 0.7));
    const text = picture ? await lines(picture) : 0;
    return { at, credits: text >= 3 || (text > 0 && dark()) };
  }

  try {
    const step = Math.max((to - from) / PICTURES, 1);
    const seen: { at: number; credits: boolean }[] = [];
    for (let at = from; at <= to; at += step) seen.push(await look(at));
    // a sign in a scene is not a roll: text again right after it, then in half of what is left
    const first = seen.findIndex(({ credits }, i) => {
      const rest = seen.slice(i);
      return credits && rest.slice(1, 3).some((s) => s.credits) && rest.filter((s) => s.credits).length >= rest.length / 2;
    });
    if (first < 1) return first === 0 ? seen[0].at : null;
    let start = seen[first].at;
    let [before, after] = [seen[first - 1].at, start];
    while (after - before > 1) {
      const middle = (before + after) / 2;
      const { at, credits } = await look(middle);
      if (credits) [start, after] = [Math.min(start, at), middle];
      else before = middle;
    }
    return start;
  } finally {
    reader.release();
  }
}
