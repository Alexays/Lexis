/**
 * Reads into an image the first of `from` that loads, and hides it while none does. A page read again names its
 * pictures again: one that could not be read then is asked for once more.
 */
export function picture(img: HTMLImageElement, from: string[]) {
  let at = 0;
  const read = () => {
    img.style.display = at < from.length ? '' : 'none';
    if (at < from.length) img.src = from[at];
  };
  img.onerror = () => {
    at++;
    read();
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
