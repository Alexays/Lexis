/** The colours a picture lends its screen, as CSS channels: the dark it sinks into and the glow it throws. */
export interface Light {
  ink: string;
  glow: string;
}

export const W = 24;
export const H = 14;
let canvas: CanvasRenderingContext2D | null = null;

export function pixels(img: HTMLImageElement): Uint8ClampedArray | null {
  canvas ??= Object.assign(document.createElement('canvas'), { width: W, height: H }).getContext('2d', { willReadFrequently: true });
  if (!canvas) return null;
  canvas.clearRect(0, 0, W, H);
  try {
    canvas.drawImage(img, 0, 0, W, H);
    return canvas.getImageData(0, 0, W, H).data;
  } catch {
    // a picture of another origin keeps its colours to itself
    return null;
  }
}

/** Fills a canvas with the picture last read, out of focus: a few pixels, rounder each time their number doubles. */
function soften(to: CanvasRenderingContext2D) {
  let from = canvas?.canvas;
  for (const width of [12, 24, 48, 96]) {
    const next = width < 96 ? document.createElement('canvas').getContext('2d') : to;
    if (!from || !next) return;
    const { height } = Object.assign(next.canvas, { width, height: (width * 7) / 12 });
    next.drawImage(from, 0, 0, width, height);
    from = next.canvas;
  }
}

/**
 * The mean of the picture brought down to a near black, and its most vivid colour brought up to a light.
 * `blurred` is given the picture out of focus, where a filter would run on the screen.
 */
export function lightOf(img: HTMLImageElement, blurred: HTMLCanvasElement): Light | null {
  const data = pixels(img);
  const to = blurred.getContext('2d');
  if (to) soften(to);
  if (!data) return null;
  const mean = [0, 0, 0];
  let vivid = [255, 255, 255];
  let best = 0;
  for (let i = 0; i < data.length; i += 4) {
    const c = [data[i], data[i + 1], data[i + 2]];
    const top = Math.max(...c);
    // vivid and bright: a dark red is no light
    const score = (top - Math.min(...c)) * top;
    for (let k = 0; k < 3; k++) mean[k] += c[k];
    if (score > best) {
      best = score;
      vivid = c;
    }
  }
  const down = 20 / Math.max(1, ...mean);
  const up = 255 / Math.max(1, ...vivid);
  return {
    ink: mean.map((c) => Math.round(6 + c * down * 0.7)).join(' '),
    // a third of white: a glow, not a paint
    glow: vivid.map((c) => Math.round(85 + (c * up * 2) / 3)).join(' '),
  };
}

/** The picture out of focus and darker, for what is not to be told yet; empty when its pixels cannot be read. */
export function veiled(img: HTMLImageElement): string {
  const to = document.createElement('canvas').getContext('2d');
  if (!pixels(img) || !to) return '';
  soften(to);
  to.fillStyle = 'rgb(0 0 0 / 0.32)';
  to.fillRect(0, 0, to.canvas.width, to.canvas.height);
  return to.canvas.toDataURL();
}

/** Whether a title's lettering is drawn in ink too dark for a dark screen. */
export function isDark(img: HTMLImageElement): boolean {
  const data = pixels(img);
  if (!data) return false;
  let light = 0;
  let cover = 0;
  for (let i = 0; i < data.length; i += 4) {
    light += (0.21 * data[i] + 0.72 * data[i + 1] + 0.07 * data[i + 2]) * data[i + 3];
    cover += data[i + 3];
  }
  return cover > 0 && light / cover < 60;
}
