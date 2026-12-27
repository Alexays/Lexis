const FOCUSABLE = ':is(button, input, a[href], [tabindex]):not([disabled], [tabindex="-1"])';

const drawn = (e: Element) => e.checkVisibility({ visibilityProperty: true }) && e.getBoundingClientRect().width > 0;
const say = (e: Element) => (e.getAttribute('aria-label') ?? e.textContent ?? '').replace(/\s+/g, ' ').trim().slice(0, 40) || e.className;

const { port1, port2 } = new MessageChannel();
const flushed = () => new Promise((r) => ((port1.onmessage = r), port2.postMessage(0)));

/** Every fault met by pressing the four arrows from each place the remote reaches, starting where it stands. */
export async function walk(root: Element = document.body): Promise<string[]> {
  const media = window.matchMedia.bind(window);
  window.matchMedia = (q) => media(q.includes('reduced-motion') ? 'all' : q);
  document.head.insertAdjacentHTML('beforeend', '<style>*, *::before, *::after { transition: none !important; animation: none !important }</style>');
  const faults = new Set<string>();
  const seen = new Set<Element>();
  const words = () => [...root.querySelectorAll('h1, h2, p, dt, dd, strong, button, [tabindex]')].filter((e) => e.textContent?.trim() && !e.closest('dialog:not([open]), [aria-hidden]') && drawn(e));
  const unread = new Set<Element>();
  const from = document.activeElement as HTMLElement;
  if (from === document.body) return ['nothing is focused'];
  const queue = [{ at: from, y: window.scrollY, x: 0 }];
  const met = new Set<Element>([from]);
  while (queue.length > 0) {
    const { at, y, x } = queue.shift()!;
    if (!at.isConnected) continue;
    seen.add(at);
    for (const key of ['ArrowRight', 'ArrowLeft', 'ArrowDown', 'ArrowUp']) {
      at.focus({ preventScroll: true });
      const rail = at.closest('[data-rail]');
      await flushed();
      window.scrollTo({ top: y, behavior: 'instant' });
      rail?.scrollTo({ left: x, behavior: 'instant' });
      // where things stood as the key was pressed: a move may scroll them
      const boxes = new Map([...root.querySelectorAll(FOCUSABLE)].map((e) => [e, e.getBoundingClientRect()]));
      at.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
      await flushed();
      const to = document.activeElement as HTMLElement;
      const move = `${key.slice(5)} from "${say(at)}"`;
      if (to === document.body) {
        faults.add(`${move} loses the focus`);
        continue;
      }
      const b = to.getBoundingClientRect();
      for (const e of words()) {
        const r = e.getBoundingClientRect();
        if (r.top >= 0 && r.bottom <= innerHeight && r.left >= 0 && r.right <= innerWidth) unread.delete(e), seen.add(e);
        else if (!seen.has(e)) unread.add(e);
      }
      if (to === at) continue;
      const a = boxes.get(at)!;
      const was = boxes.get(to) ?? b;
      const down = was.top + was.bottom - a.top - a.bottom;
      if ((key === 'ArrowDown' && down <= 0) || (key === 'ArrowUp' && down >= 0)) faults.add(`${move} goes the other way, to "${say(to)}"`);
      if (/Left|Right/.test(key) && Math.max(a.top, was.top) - Math.min(a.bottom, was.bottom) > 20) faults.add(`${move} leaves its line for "${say(to)}"`);
      if (b.top < 0 || b.bottom > innerHeight || b.left < 0 || b.right > innerWidth) faults.add(`${move} lands on "${say(to)}", cut by the screen`);
      if (met.has(to)) continue;
      met.add(to);
      queue.push({ at: to, y: window.scrollY, x: to.closest('[data-rail]')?.scrollLeft ?? 0 });
    }
  }
  for (const e of root.querySelectorAll(FOCUSABLE)) if (!met.has(e) && !e.closest('dialog:not([open])') && drawn(e)) faults.add(`"${say(e)}" is never reached`);
  for (const e of unread) if (e.isConnected) faults.add(`"${say(e)}" is never whole in sight`);
  return [...faults];
}
