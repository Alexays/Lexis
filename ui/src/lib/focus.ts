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
 * shown, else its head), "head" on its first item, and by geometry (the item nearest the move) when it says nothing.
 */
function sectionEntry(next: HTMLElement, active: Element): HTMLElement {
  const section = next.closest('[data-focus-section]');
  if (!section || section.contains(active)) return next;
  const entry = section.getAttribute('data-focus-section');
  if (!entry) return next;
  const current = entry === 'current' && section.querySelector<HTMLElement>('[aria-current]:not([aria-current="false"]), [aria-selected="true"]');
  return current || (section.querySelector<HTMLElement>(FOCUSABLE_SELECTOR) ?? next);
}

/** tvOS's safe area at the top and bottom of a 1080p screen (UIScreen overscan compensation, 60 points). */
const OVERSCAN = 60;

/** A card's width in a rail while closed: the narrower of two neighbours, one of which may be open under the remote. */
function closedWidth(rail: Element): number {
  const [a, b = a] = rail.children;
  return Math.min((a as HTMLElement).offsetWidth, (b as HTMLElement).offsetWidth);
}

export function moveSpatialFocus(
  direction: Direction,
  root: ParentNode = document.querySelector('dialog[open]') ?? document,
): boolean {
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  // along a rail only its own cards are measured, until its end
  const rail = direction === 'left' || direction === 'right' ? active?.closest('[data-rail]') : null;
  if (rail && rail !== root && root.contains(rail) && moveSpatialFocus(direction, rail)) return true;

  const all = root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR);
  let candidates: SpatialCandidate<HTMLElement>[] = [];

  for (let i = 0; i < all.length; i++) {
    const item = all[i];
    if (item === active) continue;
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

  if (!active || active === document.body) {
    sectionEntry(candidates[0].item, document.body).focus({ preventScroll: false });
    return true;
  }

  const { left, top, right, bottom, width, height } = active.getBoundingClientRect();
  // a card open in its rail leaves for the column it stood in closed
  const from = active.closest('[data-rail]');
  const origin = { left, top, right: from && (direction === 'up' || direction === 'down') ? left + closedWidth(from) : right, bottom, width, height };
  const own = active.closest('[data-focus-section]')?.getBoundingClientRect();
  let picked: HTMLElement | null;
  // up and down never cross to a section standing beside this one
  for (;;) {
    picked = pickBestCandidate(origin, candidates, direction);
    if (!picked) return false;
    const other = direction === 'up' || direction === 'down' ? picked.closest('[data-focus-section]') : null;
    const box = other?.getBoundingClientRect();
    if (!own || !box || (own.left < box.right && box.left < own.right) || own.top >= box.bottom || box.top >= own.bottom) break;
    candidates = candidates.filter((c) => !other!.contains(c.item));
  }
  // a section hit by its box is entered on its item nearest the move
  if (picked.hasAttribute('data-focus-section')) {
    const box = picked;
    picked = pickBestCandidate(origin, candidates.filter((c) => c.item !== box && box.contains(c.item)), direction) ?? box.querySelector<HTMLElement>(FOCUSABLE_SELECTOR)!;
  }
  const next = sectionEntry(picked, active);

  next.focus({ preventScroll: true });
  // tvOS's scroll view: an item reaching into the overscan inset is scrolled to the middle (as far as the content
  // goes), which leaves a lifted card room to grow; one clear of it stays put
  const box = next.getBoundingClientRect();
  const block = box.top < OVERSCAN || box.bottom > window.innerHeight - OVERSCAN ? 'center' : 'nearest';
  const still = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const behavior = still ? 'instant' : 'smooth';
  next.scrollIntoView({ block, inline: 'nearest', behavior });
  // a rail brings the card to its start, where it stands once the one left has closed
  const into = next.closest<HTMLElement>('[data-rail]');
  if (into && next.parentElement === into) {
    const pitch = closedWidth(into) + parseFloat(getComputedStyle(into).columnGap);
    into.scrollTo({ left: [...into.children].indexOf(next) * pitch, behavior });
  }
  return true;
}

export interface GlobalKeyHandlers {
  onBack: () => boolean;
  isPlayerOpen: () => boolean;
}

/**
 * Installs global 10-foot spatial navigation when outside the video player
 * and not actively typing in a form field.
 */
export function attachSpatialNavigation(handlers: GlobalKeyHandlers): () => void {
  function onKeyDown(e: KeyboardEvent): void {
    if (handlers.isPlayerOpen()) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;

    const active = document.activeElement;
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

  window.addEventListener('keydown', onKeyDown);
  return () => window.removeEventListener('keydown', onKeyDown);
}

const SCREEN_READ = 'screenread';

/** On a screen's root: tells its level each time its read settles (busy false), loaded, failed or empty. */
export function screenRead(root: HTMLElement, busy: boolean) {
  const tell = (b: boolean) => void (b || root.dispatchEvent(new Event(SCREEN_READ, { bubbles: true })));
  tell(busy);
  return { update: tell };
}

/**
 * A level pushed over the tabs lands the remote on its autofocus item, else its first, once its screen is first read, or on a Back it
 * gets when it has none, unless the remote is already somewhere live. A tab level (no onBack) leaves it on the bar.
 */
export function levelBack(level: HTMLElement, params: { label: string; onBack: (() => void) | null; shown: boolean }) {
  let back: HTMLButtonElement | null = null;
  // read while another level stood over it: it lands once it shows
  let owed = false;
  const land = () => {
    owed = !params.shown;
    if (!params.onBack || owed) return;
    // autofocus marks a screen's default focus (tvOS .defaultFocus)
    let first = level.querySelector<HTMLElement>('[autofocus]') ?? level.querySelector<HTMLElement>(FOCUSABLE_SELECTOR);
    if (!first) {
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
    if (!live) first.focus({ preventScroll: true });
  };
  level.addEventListener(SCREEN_READ, land, { once: true });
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
