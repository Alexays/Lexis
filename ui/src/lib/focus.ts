export type Direction = 'left' | 'right' | 'up' | 'down';

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

export interface SpatialCandidate<T> {
  item: T;
  rect: Box;
}

/**
 * Pure 10-foot TV spatial focus scorer.
 * Favors items strictly in the requested direction, prioritizing same-axis alignment
 * (small orthogonal delta) while preferring the nearest item along the primary axis.
 */
export function pickBestCandidate<T>(
  origin: Box,
  candidates: ReadonlyArray<SpatialCandidate<T>>,
  direction: Direction,
  slack = 0,
): T | null {
  // a move up or down leaves by the middle of the item, and stands in line with anything that spans it
  const ox = (origin.left + origin.right) / 2;
  const oy = (origin.top + origin.bottom) / 2;

  let best: T | null = null;
  let bestScore = Number.POSITIVE_INFINITY;

  for (const cand of candidates) {
    const r = cand.rect;
    if (r.width <= 0 || r.height <= 0) continue;

    const cx = (r.left + r.right) / 2;
    const cy = (r.top + r.bottom) / 2;
    const dx = cx - ox;
    const dy = cy - oy;

    // left and right stay on their line: with nothing beside it, an item is the end of it
    if ((direction === 'left' || direction === 'right') && Math.max(origin.top, r.top) - Math.min(origin.bottom, r.bottom) > slack) continue;

    let primary = 0;
    let ortho = 0;

    switch (direction) {
      case 'right':
        if (dx <= 2) continue;
        primary = Math.max(0, r.left - origin.right) + dx * 0.35;
        ortho = Math.abs(dy);
        break;
      case 'left':
        if (dx >= -2) continue;
        primary = Math.max(0, origin.left - r.right) + -dx * 0.35;
        ortho = Math.abs(dy);
        break;
      case 'down':
        if (dy <= 2) continue;
        primary = Math.max(0, r.top - origin.bottom) + dy * 0.35;
        ortho = Math.max(0, r.left - ox, ox - r.right);
        break;
      case 'up':
        if (dy >= -2) continue;
        primary = Math.max(0, origin.top - r.bottom) + -dy * 0.35;
        ortho = Math.max(0, r.left - ox, ox - r.right);
        break;
    }

    // Weight orthogonal offset heavier so horizontal rail moves stay in the same rail
    // and vertical moves land cleanly on the closest column.
    const orthoWeight = direction === 'left' || direction === 'right' ? 2.6 : 1.7;
    const score = primary + ortho * orthoWeight;

    if (score < bestScore) {
      bestScore = score;
      best = cand.item;
    }
  }

  return best;
}

const FOCUSABLE_SELECTOR =
  ':is(button, input, select, textarea):not([disabled]):not([tabindex="-1"]), a[href], [tabindex]:not([tabindex="-1"]), [data-focusable="true"]';

function isEditable(el: Element | null): boolean {
  if (!el) return false;
  const tag = el.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || (el as HTMLElement).isContentEditable;
}

/**
 * Where a move landing on `next` really goes. A `data-focus-section` is entered from outside as its value
 * says, as a tvOS section's default focus: "current" on the item it marks current (the open tab, the season
 * shown, else its head), "head" on its first item, "open" on its open card, and by geometry (the item nearest the move)
 * when it has none or says nothing.
 */
export function sectionEntry(next: HTMLElement, active: Element): HTMLElement {
  const section = next.closest('[data-focus-section]');
  if (!section || section.contains(active)) return next;
  const entry = section.getAttribute('data-focus-section');
  if (!entry) return next;
  if (entry === 'open') return section.querySelector<HTMLElement>('.open') ?? next;
  const current = entry === 'current' && section.querySelector<HTMLElement>('[aria-current]:not([aria-current="false"]), [aria-selected="true"]');
  return current || (section.querySelector<HTMLElement>(FOCUSABLE_SELECTOR) ?? next);
}

const drawn = (el: Element) => el.getClientRects().length > 0;

/** The first item in `area` the remote can stand on, `area` itself included. */
export function firstIn(area: Element): HTMLElement | undefined {
  return [area, ...area.querySelectorAll(FOCUSABLE_SELECTOR)].find((el) => el.matches(FOCUSABLE_SELECTOR) && drawn(el)) as HTMLElement | undefined;
}

/** Where the remote starts on a level: its autofocus item (tvOS .defaultFocus), else its first, as its section is entered. */
function defaultFocus(level: Element): HTMLElement | undefined {
  const first = firstIn(level.querySelector('[autofocus]') ?? level) ?? firstIn(level);
  return first && sectionEntry(first, document.body);
}

/** An item the remote is on, and where it goes should that one be removed: its neighbours, then what held it. */
export interface Place {
  item: HTMLElement;
  trail: Element[];
}

export function placeOf(item: HTMLElement): Place {
  // beside a title's card stands another card, not the See All that ends its rail
  const trail = [item.nextElementSibling, item.previousElementSibling].filter((el) => el instanceof HTMLElement && (!item.dataset.title || el.dataset.title)) as Element[];
  for (let el = item.parentElement; el && el !== document.body && !el.hasAttribute('data-level'); el = el.parentElement) trail.push(el);
  return { item, trail };
}

/** Puts the remote back on an item, on the same one made anew in a row that moved, or along its trail. */
export function returnTo({ item, trail }: Place): void {
  if (item.isConnected && drawn(item)) return item.focus({ preventScroll: true });
  // its whole screen went with it
  if (!trail.some((el) => el.isConnected)) return;
  const key = item.dataset.focusKey;
  const anew = key ? [...document.querySelectorAll(`[data-level]:not([hidden]) [data-focus-key="${CSS.escape(key)}"]`)] : [];
  for (const el of [...anew, ...trail]) {
    const next = el.isConnected && firstIn(el.querySelector('[autofocus]') ?? el);
    if (!next) continue;
    next.focus({ preventScroll: true });
    // a finger keeps the page where it left it
    if (next.matches(':focus-visible')) next.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    return;
  }
}

/** The place the remote was on last. */
let held: Place | null = null;

/** The remote stays somewhere: off a removed item, and back on one that moved or is enabled again. */
function keepFocus(changes: MutationRecord[]): void {
  if (!held || document.activeElement !== document.body) return;
  const { item } = held;
  const back = (c: MutationRecord) => (c.attributeName ? c.target === item : [...c.addedNodes].some((n) => n.contains(item)));
  // a field left on purpose stays left
  if (!item.isConnected || changes.some(back)) returnTo(held);
}

/** How far from the edge of the screen stands the card before the one under the remote: room for its ring. */
const EDGE = 24;

/** Where a rail stands for each of its cards: the one before it whole on its left, as far as the rail's end lets it. */
export function railStops(rail: HTMLElement): number[] {
  const cards = [...rail.children] as HTMLElement[];
  const { columnGap, paddingLeft } = getComputedStyle(rail);
  const pitch = cards[0].offsetWidth + parseFloat(columnGap);
  const end = rail.scrollWidth - rail.clientWidth;
  return cards.map((_, i) => (i ? Math.min((i - 1) * pitch + parseFloat(paddingLeft) - EDGE, end) : 0));
}

/** Between two rows of a grid: what stands beside the gap enters either of them. */
const ROW_GAP = 40;

/** tvOS's safe area at the top and bottom of a 1080p screen (UIScreen overscan compensation, 60 points). */
const OVERSCAN = 60;

/** How far the picture under the remote leans after the finger, in rem: 12 points on a television. */
const LEAN = 0.75;

/** The slide that leans it that far, in points across and down: the engine's step from one arrow to the next. */
const STEP = [320, 260];

export function moveSpatialFocus(
  direction: Direction,
  root: ParentNode = document.querySelector('dialog[open]') ?? document,
): boolean {
  const at = document.activeElement;
  // an item disabled under the remote loses the focus, not its place
  const active = at instanceof HTMLElement && at !== document.body ? at : held && root.contains(held.item) && drawn(held.item) ? held.item : null;
  const vertical = direction === 'up' || direction === 'down';
  const still = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const behavior = still ? 'instant' : 'smooth';
  // a text longer than the screen is read to its end before it is left
  const read = active?.getBoundingClientRect();
  if (read && vertical && read.height > window.innerHeight - 2 * OVERSCAN) {
    const text = active instanceof HTMLDialogElement ? active : window;
    if (text !== window || (direction === 'down' ? read.bottom > window.innerHeight - OVERSCAN + 1 : read.top < OVERSCAN - 1)) {
      text.scrollBy({ top: (direction === 'down' ? 0.6 : -0.6) * window.innerHeight, behavior });
      return true;
    }
  }
  // along a rail only its own cards are measured, until its end
  const rail = !vertical ? active?.closest('[data-rail]') : null;
  if (rail && rail !== root && root.contains(rail) && moveSpatialFocus(direction, rail)) return true;

  const all = root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR);
  let candidates: SpatialCandidate<HTMLElement>[] = [];

  for (let i = 0; i < all.length; i++) {
    const item = all[i];
    // what fades out is no place to go
    if (item === active || item.closest('[inert]')) continue;
    const rect = item.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) continue;
    candidates.push({ item, rect });
  }
  // a section is also hit by its whole box, as a tvOS focus section is: down from any tab of the bar
  // enters the row of pills under it, however far its pills stand from that tab
  const items = candidates.length;
  for (const section of root.querySelectorAll<HTMLElement>('[data-focus-section]')) {
    if (active && section.contains(active)) continue;
    const rect = section.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0 && section.querySelector(FOCUSABLE_SELECTOR)) candidates.push({ item: section, rect });
  }
  if (items === 0) return false;

  if (!active) {
    // nothing is focused: a move lands on the level shown; while that one is empty, down never climbs to the bar
    const level = root.querySelector('[data-level]:not([hidden])');
    const start = (level && defaultFocus(level)) ?? (level && direction === 'down' ? null : sectionEntry(candidates[0].item, document.body));
    start?.focus({ preventScroll: false });
    return !!start;
  }

  const { x, y, width, height } = active.getBoundingClientRect();
  // a field is left from its start, where its words are
  const origin = new DOMRect(x, y, isEditable(active) ? 1 : width, height);
  const own = active.closest('[data-focus-section]')?.getBoundingClientRect();
  let picked: HTMLElement | null;
  // up and down never cross to a section standing to the side of this one
  for (;;) {
    picked = pickBestCandidate(origin, candidates, direction);
    if (!picked) return false;
    const other = vertical ? picked.closest('[data-focus-section]') : null;
    const box = other?.getBoundingClientRect();
    if (!own || !box || (own.left < box.right && box.left < own.right)) break;
    candidates = candidates.filter((c) => !other!.contains(c.item));
  }
  // a section hit by its box is entered on its item nearest the move
  if (picked.hasAttribute('data-focus-section')) {
    const box = picked;
    picked = pickBestCandidate(origin, candidates.filter((c) => c.item !== box && box.contains(c.item)), direction, ROW_GAP) ?? (vertical ? box.querySelector<HTMLElement>(FOCUSABLE_SELECTOR) : null);
    // the cards beside are still being read
    if (!picked) return false;
  }
  // an entry standing the other way is no way in
  const entry = sectionEntry(picked, active);
  let next = !vertical || pickBestCandidate(origin, [{ item: entry, rect: entry.getBoundingClientRect() }], direction) ? entry : picked;
  const into = next.closest<HTMLElement>('[data-rail]');
  const cards = into ? ([...into.children] as HTMLElement[]) : [];
  const stops = into ? railStops(into) : [];
  // up and down leave a rail where it stands: it is entered on a card it does not move for
  if (vertical && into && !into.contains(active)) {
    const off = stops.map((stop) => Math.abs(stop - into.scrollLeft));
    const least = Math.min(...off);
    const there = cards.filter((_, i) => off[i] === least);
    if (!there.includes(next)) next = pickBestCandidate(origin, there.map((item) => ({ item, rect: item.getBoundingClientRect() })), direction) ?? next;
  }

  next.focus({ preventScroll: true });
  // tvOS's scroll view: an item reaching into the overscan inset is scrolled to the middle (as far as the content
  // goes), which leaves a lifted card room to grow; one clear of it stays put
  const box = next.getBoundingClientRect();
  const tall = box.height > window.innerHeight - 2 * OVERSCAN;
  const block = tall ? (direction === 'up' ? 'end' : 'start') : box.top < OVERSCAN || box.bottom > window.innerHeight - OVERSCAN ? 'center' : 'nearest';
  next.scrollIntoView({ block, inline: 'nearest', behavior });
  // to its own stop, where it stands once those moved aside are back
  if (into && next.parentElement === into) into.scrollTo({ left: stops[cards.indexOf(next)], behavior });
  return true;
}

export interface GlobalKeyHandlers {
  onBack: () => boolean;
  isPlayerOpen: () => boolean;
  /** Play pressed on a title's card. */
  onPlay: (titleId: number) => void;
}

/**
 * Installs global 10-foot spatial navigation when outside the video player
 * and not actively typing in a form field.
 */
export function attachSpatialNavigation(handlers: GlobalKeyHandlers): () => void {
  // Select on a card of a title or a channel acts as it is let go: held, it asks for its menu, as a finger held on it
  // does.
  const HELD = 500;
  let holding = 0;
  // the button under Select, which theme.css draws pressed until it is let go or the remote leaves it
  let pressed: HTMLElement | null = null;

  function letUp(): void {
    clearTimeout(holding);
    holding = 0;
    pressed?.removeAttribute('data-pressed');
    pressed = null;
  }

  function onKeyUp(e: KeyboardEvent): void {
    if (e.key !== 'Enter') return;
    const acts = holding !== 0;
    letUp();
    if (acts) (document.activeElement as HTMLElement | null)?.click();
  }

  function onKeyDown(e: KeyboardEvent): void {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const active = document.activeElement;
    if (e.key === 'Enter' && !e.repeat && active instanceof HTMLButtonElement) {
      letUp();
      pressed = active;
      active.dataset.pressed = '';
    }
    if (handlers.isPlayerOpen()) return;

    if (active instanceof HTMLElement && active.matches('[data-title], [data-channel]') && (e.key === 'Enter' || e.key === ' ')) {
      e.preventDefault();
      if (e.repeat) return;
      if (e.key === ' ') {
        if (active.dataset.title) handlers.onPlay(Number(active.dataset.title));
        else active.click();
      } else {
        holding = window.setTimeout(() => {
          holding = 0;
          active.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
        }, HELD);
      }
      return;
    }
    // the press that opened a menu goes on over its first line
    if (e.key === 'Enter' && e.repeat) return e.preventDefault();
    const editing = isEditable(active);

    // back closes an open menu before it leaves the screen
    const menu = document.querySelector('dialog[open]');
    if (menu instanceof HTMLDialogElement && (e.key === 'Escape' || (e.key === 'Backspace' && !editing))) {
      menu.close();
      e.preventDefault();
      return;
    }

    // Back is offered to the focused element first: a screen with a depth of its own (a pane, a form)
    // takes it by cancelling the 'back' event, else the app goes back a level.
    if (e.key === 'Escape' || (e.key === 'Backspace' && !editing)) {
      const back = new Event('back', { bubbles: true, cancelable: true });
      (active ?? document.body).dispatchEvent(back);
      if (back.defaultPrevented || handlers.onBack()) e.preventDefault();
      return;
    }

    if (editing) {
      // Allow ArrowDown/ArrowUp to escape out of single-line text inputs into results.
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        const dir: Direction = e.key === 'ArrowDown' ? 'down' : 'up';
        if (moveSpatialFocus(dir)) {
          e.preventDefault();
        }
      }
      return;
    }

    switch (e.key) {
      // the remote moves the focus and nothing else: a move with nowhere to go leaves the page where it is
      case 'ArrowLeft':
      case 'ArrowRight':
      case 'ArrowUp':
      case 'ArrowDown':
        e.preventDefault();
        moveSpatialFocus(e.key.slice(5).toLowerCase() as Direction);
        break;
      case 'Enter':
        // with nothing focused, select only lands focus, as an arrow does
        if (!active || active === document.body) {
          if (moveSpatialFocus('down')) e.preventDefault();
        } else if (active instanceof HTMLElement && active.getAttribute('data-focusable') === 'true' && active.tagName !== 'BUTTON') {
          active.click();
          e.preventDefault();
        }
        break;
    }
  }

  // the finger on the remote, where this item's lean counts from, and the picture in it that follows
  let finger: Touch | undefined;
  let from: number[] | undefined;
  let leaning: HTMLElement | null = null;

  function letGo(): void {
    leaning?.style.removeProperty('transition-property');
    leaning?.style.removeProperty('transform');
    leaning = null;
    from = finger && [finger.clientX, finger.clientY];
  }

  function onTouch(e: TouchEvent): void {
    finger = e.touches[0];
    if (e.type !== 'touchmove' || !from) return letGo();
    if (!leaning) {
      const at = document.activeElement;
      if (!at?.matches('.remote :focus-visible') || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
      leaning = at.querySelector('.leans');
      if (!leaning) return;
      leaning.style.transitionProperty = 'scale';
    }
    const at = [finger.clientX, finger.clientY];
    // never more than a step behind the finger, so that the lean turns back with it
    from = from.map((start, i) => Math.max(at[i] - STEP[i], Math.min(at[i] + STEP[i], start)));
    const [x, y] = from.map((start, i) => (LEAN * (at[i] - start)) / STEP[i]);
    leaning.style.transform = `translate(${x}rem, ${y}rem)`;
  }

  const onFocusIn = (e: FocusEvent) => {
    letGo();
    letUp();
    held = placeOf(e.target as HTMLElement);
  };
  // a press on nothing lets go of the focus on purpose
  const onPointerDown = () => (held = null);
  const kept = new MutationObserver(keepFocus);
  kept.observe(document.body, { childList: true, subtree: true, attributeFilter: ['disabled'] });
  window.addEventListener('keydown', onKeyDown);
  window.addEventListener('keyup', onKeyUp);
  window.addEventListener('focusin', onFocusIn);
  window.addEventListener('pointerdown', onPointerDown);
  const touches = ['touchstart', 'touchmove', 'touchend', 'touchcancel'] as const;
  for (const type of touches) window.addEventListener(type, onTouch, { passive: true });
  return () => {
    kept.disconnect();
    window.removeEventListener('keydown', onKeyDown);
    window.removeEventListener('keyup', onKeyUp);
    window.removeEventListener('focusin', onFocusIn);
    window.removeEventListener('pointerdown', onPointerDown);
    for (const type of touches) window.removeEventListener(type, onTouch);
  };
}

const SCREEN_READ = 'screenread';

/** On a screen's root: tells its level each time its read settles (busy false), loaded, failed or empty. */
export function screenRead(root: HTMLElement, busy: boolean) {
  const tell = (b: boolean) => void (b || root.dispatchEvent(new Event(SCREEN_READ, { bubbles: true })));
  tell(busy);
  return { update: tell };
}

/**
 * A level lands the remote on its default focus each time its screen is read, unless the remote is already somewhere
 * live (the bar, for a tab just selected). One pushed over the tabs with nothing to focus gets a Back for it.
 */
export function levelBack(level: HTMLElement, params: { label: string; onBack: (() => void) | null; shown: boolean }) {
  let back: HTMLButtonElement | null = null;
  // read while another level stood over it: it lands once it shows
  let owed = false;
  const land = () => {
    owed = !params.shown;
    if (owed) return;
    let first = defaultFocus(level);
    if (!first && params.onBack) {
      first = back = document.createElement('button');
      back.type = 'button';
      back.className = 'btn level-back';
      back.textContent = params.label;
      back.onclick = () => params.onBack?.();
      level.append(back);
    }
    // the remote stays where it is live: on this level already, or anywhere not hidden under it
    const at = document.activeElement;
    const live = at && at !== document.body && at.isConnected && !at.closest('[hidden]');
    if (live) return;
    // this very read moved its item, or took it away
    if (held) returnTo(held);
    if (document.activeElement === document.body) first?.focus({ preventScroll: true });
  };
  level.dataset.level = '';
  level.addEventListener(SCREEN_READ, land);
  return {
    update(next: typeof params) {
      params = next;
      if (back) back.textContent = next.label;
      // after the flush that shows it and drops the level that stood over it
      if (owed && next.shown) queueMicrotask(land);
    },
    destroy() {
      level.removeEventListener(SCREEN_READ, land);
      back?.remove();
    },
  };
}
