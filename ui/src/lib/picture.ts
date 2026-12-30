import { enters } from './enters.ts';
import { veiled } from './light.ts';

/** Ends the address of a picture that shows out of focus alone: theme.css hides it until it does. */
export const VEIL = '#veil';

/** How long, in ms, a picture may take to come and still be drawn at once. */
const PROMPT = 100;

/**
 * Reads into an image the first of `from` that loads, and hides it while none does. A page read again names its
 * pictures again: one that could not be read then is asked for once more.
 */
export function picture(img: HTMLImageElement, from: string[]) {
  let at = 0;
  let asked = 0;
  img.crossOrigin = 'anonymous';
  const read = () => {
    asked = performance.now();
    img.style.display = at < from.length ? '' : 'none';
    if (at < from.length) img.src = from[at];
  };
  img.onerror = () => {
    at++;
    read();
  };
  img.onload = () => {
    if (img.src.endsWith(VEIL)) img.src = veiled(img);
    else if (performance.now() - asked > PROMPT) enters(img);
  };
  read();
  return {
    update(next: string[]) {
      const same = next.join() === from.join();
      if (same && at < from.length) return;
      from = next;
      at = 0;
      read();
    },
  };
}
