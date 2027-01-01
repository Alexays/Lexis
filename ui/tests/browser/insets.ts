export type Insets = Record<'top' | 'right' | 'bottom' | 'left', number>;

const CONTROL = 'button, input, a[href], [tabindex]:not([tabindex="-1"], dialog)';
const say = (e: Element) => (e.getAttribute('aria-label') ?? e.textContent ?? '').replace(/\s+/g, ' ').trim().slice(0, 40) || e.className;

/** What is drawn under an inset that no scroll takes any further from it (controls with all they show, focus rings, lines
 *  of text), the controls that stand on each other, those of the head under a message, and
 *  those of the player under a panel. */
export function under(insets: Insets): string[] {
  const faults = new Set<string>();
  const page = document.documentElement;
  const check = (e: Element, drawn: DOMRect, ring = 0) => {
    let [left, top, right, bottom] = [drawn.left - ring, drawn.top - ring, drawn.right + ring, drawn.bottom + ring];
    const free = { left: false, top: false, right: false, bottom: false };
    for (let at: Element | null = e; at; at = at.parentElement) {
      const { overflowX, overflowY, position, clipPath } = getComputedStyle(at);
      if (clipPath !== 'none') return;
      if (at !== page && at !== document.body && !(ring && at === e)) {
        const box = at.getBoundingClientRect();
        if (overflowX !== 'visible') [left, right] = [Math.max(left, box.left), Math.min(right, box.right)];
        if (overflowY !== 'visible') [top, bottom] = [Math.max(top, box.top), Math.min(bottom, box.bottom)];
      }
      if (at === page || /auto|scroll/.test(overflowX)) {
        free.left ||= at.scrollLeft > 0;
        free.right ||= at.scrollLeft + at.clientWidth < at.scrollWidth - 1;
      }
      if (at === page || /auto|scroll/.test(overflowY)) {
        free.top ||= at.scrollTop > 0;
        free.bottom ||= at.scrollTop + at.clientHeight < at.scrollHeight - 1;
      }
      if (position === 'fixed') break;
    }
    if (bottom > 0 && top < innerHeight && left < innerWidth && right > innerWidth + 0.5 && !free.right) faults.add(`"${say(e)}" is ${Math.round(right - innerWidth)} past the edge of the screen`);
    [left, top, right, bottom] = [Math.max(left, 0), Math.max(top, 0), Math.min(right, innerWidth), Math.min(bottom, innerHeight)];
    if (right - left < 1 || bottom - top < 1) return;
    const over = { left: insets.left - left, top: insets.top - top, right: right - innerWidth + insets.right, bottom: bottom - innerHeight + insets.bottom };
    for (const edge of ['left', 'top', 'right', 'bottom'] as const) {
      if (insets[edge] && over[edge] > 0.5 && !free[edge]) faults.add(`"${say(e)}" is ${Math.round(over[edge])} under the ${edge} inset`);
    }
  };
  for (const e of document.body.querySelectorAll('*')) {
    if (e.closest('script, style, svg') || !e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    if (e.closest(CONTROL)) check(e, e.getBoundingClientRect());
    const { outlineStyle, outlineWidth, outlineOffset } = getComputedStyle(e);
    if (outlineStyle !== 'none') check(e, e.getBoundingClientRect(), parseFloat(outlineWidth) + parseFloat(outlineOffset));
    for (const text of e.childNodes) {
      if (text.nodeType !== Node.TEXT_NODE || !text.textContent?.trim()) continue;
      const range = document.createRange();
      range.selectNodeContents(text);
      for (const line of range.getClientRects()) check(e, line);
    }
  }
  // two controls laid out one after the other
  const rows = new Map<Element, Element[]>();
  for (const e of document.querySelectorAll(CONTROL)) {
    if (!e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    let root = e;
    while (root !== document.body && /static|relative/.test(getComputedStyle(root).position)) root = root.parentElement!;
    rows.set(root, [...(rows.get(root) ?? []), e]);
  }
  for (const all of rows.values()) {
    const boxes = all.map((e) => e.getBoundingClientRect());
    all.forEach((e, i) => {
      for (let j = 0; j < i; j++) {
        const [a, b] = [boxes[i], boxes[j]];
        // more than the one under the focus grows
        const meet = Math.min(a.right, b.right) - Math.max(a.left, b.left) > 10 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 10;
        if (meet && !all[j].contains(e) && !e.contains(all[j])) faults.add(`"${say(e)}" stands on "${say(all[j])}"`);
      }
    });
  }
  for (const message of document.querySelectorAll('.toast, .status-pill')) {
    const over = message.getBoundingClientRect();
    for (const e of document.querySelectorAll('.app-shell .back, .pill .tab, .live-screen nav button')) {
      const { left, top, right, bottom } = e.getBoundingClientRect();
      if (e.checkVisibility() && left < over.right && right > over.left && top < over.bottom && bottom > over.top) faults.add(`"${say(e)}" is under "${say(message)}"`);
    }
  }
  for (const panel of document.querySelectorAll('.player-root > .ask, .player-root .stats')) {
    const over = panel.getBoundingClientRect();
    const player = panel.closest('.player-root')!;
    const scrolls = getComputedStyle(player).overflowY === 'auto' && player.scrollTop + player.clientHeight < player.scrollHeight - 1;
    for (const e of player.querySelectorAll('button, input, .heading *')) {
      if (panel.contains(e) || !e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
      // what scrolls comes out from under it
      if (scrolls && getComputedStyle(e).position !== 'fixed') continue;
      const { left, top, right, bottom } = e.getBoundingClientRect();
      if (left < over.right && right > over.left && top < over.bottom && bottom > over.top) faults.add(`"${say(e)}" is under "${say(panel)}"`);
    }
  }
  return [...faults];
}

/** Everything that scrolls brought to its start or to its end. */
export function scrollAll(end: boolean) {
  for (const e of [document.documentElement, ...document.body.querySelectorAll('*')]) {
    const { overflowX, overflowY } = getComputedStyle(e);
    if (e === document.documentElement || /auto|scroll/.test(overflowX + overflowY)) e.scrollTo({ top: end ? e.scrollHeight : 0, left: end ? e.scrollWidth : 0, behavior: 'instant' });
  }
}
