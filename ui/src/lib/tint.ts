import { H, pixels, W } from './light.ts';

/** What a channel's logo lends what stands behind it, as CSS channels. */
export interface Tint {
  /** The colour it wears most, dark enough for white words, or its ground when white shows on it; null for one in greys. */
  own: string | null;
  /** The plain ground it is drawn on, when it brings one. */
  ground: string | null;
  /** Lettering alone with nothing light on it, which would sink into what is behind. */
  dark: boolean;
}

/** The luminance white words read over, and the one a white mark still shows on. */
const DEEP = 0.12;
const SHOWS = 0.5;
const luminance = (c: ArrayLike<number>) => 0.21 * (c[0] / 255) ** 2.2 + 0.72 * (c[1] / 255) ** 2.2 + 0.07 * (c[2] / 255) ** 2.2;

export function tintOf(img: HTMLImageElement): Tint | null {
  const data = pixels(img);
  if (!data) return null;
  // each hue's colours, by how vivid they are
  const hues = Array.from({ length: 12 }, () => [0, 0, 0, 0]);
  let cover = 0;
  let light = 0;
  for (let i = 0; i < data.length; i += 4) {
    const [r, g, b, a] = data.subarray(i, i + 4);
    const top = Math.max(r, g, b);
    const chroma = top - Math.min(r, g, b);
    cover += a;
    if (luminance([r, g, b]) > SHOWS) light += a;
    if (!chroma) continue;
    const hue = top === r ? (g - b) / chroma + 6 : top === g ? (b - r) / chroma + 2 : (r - g) / chroma + 4;
    const weight = (chroma * a) / 255;
    const sum = hues[Math.floor(hue * 2) % 12];
    [r, g, b, 1].forEach((v, k) => (sum[k] += v * weight));
  }
  const most = hues.reduce((a, b) => (b[3] > a[3] ? b : a));
  const corners = [0, W - 1, W * (H - 1), W * H - 1].map((at) => data.subarray(at * 4, at * 4 + 4));
  const ground = corners.every((c) => c[3] > 250) ? [...corners[0].subarray(0, 3)].join(' ') : null;
  let own: string | null = null;
  if (ground && luminance(corners[0]) < SHOWS) own = ground;
  else if (most[3] > cover * 0.05) {
    const colour = most.slice(0, 3).map((v) => v / most[3]);
    const down = Math.min(1, (DEEP / luminance(colour)) ** (1 / 2.2));
    own = colour.map((v) => Math.round(v * down)).join(' ');
  }
  return { own, ground, dark: !ground && light < cover * 0.08 };
}
