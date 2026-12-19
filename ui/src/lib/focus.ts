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
        ortho = Math.abs(dx);
        break;
      case 'up':
        if (dy >= -2) continue;
        primary = Math.max(0, origin.top - r.bottom) + -dy * 0.35;
        ortho = Math.abs(dx);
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
  'button:not([disabled]), a[href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"]), [data-focusable="true"]';

function isEditable(el: Element | null): boolean {
  if (!el) return false;
  const tag = el.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || (el as HTMLElement).isContentEditable;
}

// The last element focused inside each `data-focus-section`, as a tvOS focus section remembers it.
const sectionMemory = new WeakMap<Element, HTMLElement>();

function rememberInSection(e: FocusEvent): void {
  const target = e.target;
  if (!(target instanceof HTMLElement)) return;
  const section = target.closest('[data-focus-section]');
  if (section) sectionMemory.set(section, target);
}

/**
 * Where a move landing on `next` really goes: entering a section from outside lands on the item it marks
 * current (the open tab, the season shown), else on what it last held, else on its head.
 */
function sectionEntry(next: HTMLElement, active: Element): HTMLElement {
  const section = next.closest('[data-focus-section]');
  if (!section || section.contains(active)) return next;
  const current = section.querySelector<HTMLElement>('[aria-current]:not([aria-current="false"]), [aria-selected="true"]');
  if (current) return current;
  const held = sectionMemory.get(section);
  if (held && held.isConnected && section.contains(held)) return held;
  return section.querySelector<HTMLElement>(FOCUSABLE_SELECTOR) ?? next;
}

export function moveSpatialFocus(
  direction: Direction,
  root: ParentNode = document.querySelector('dialog[open]') ?? document,
): boolean {
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const all = root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR);
  const candidates: SpatialCandidate<HTMLElement>[] = [];

  for (let i = 0; i < all.length; i++) {
    const item = all[i];
    if (item === active) continue;
    const rect = item.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) continue;
    candidates.push({ item, rect });
  }
  if (candidates.length === 0) return false;

  if (!active || active === document.body) {
    sectionEntry(candidates[0].item, document.body).focus({ preventScroll: false });
    return true;
  }

  const picked = pickBestCandidate(active.getBoundingClientRect(), candidates, direction);
  if (!picked) return false;
  const next = sectionEntry(picked, active);

  next.focus({ preventScroll: true });
  next.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
  return true;
}

// Focused `data-focus-key` and scroll offset per screen, kept while a screen is unmounted.
const savedFocus = new Map<string, { key: string; scrollY: number }>();

export function rememberFocus(scope: string): void {
  const key = document.activeElement?.closest('[data-focus-key]')?.getAttribute('data-focus-key');
  if (key) savedFocus.set(scope, { key, scrollY: window.scrollY });
}

export function forgetFocus(scope: string): void {
  savedFocus.delete(scope);
}

/** Focuses the element remembered for `scope` once it is rendered, then forgets it. */
export function restoreFocus(scope: string): void {
  const saved = savedFocus.get(scope);
  if (!saved) return;
  const target = document.querySelector<HTMLElement>(`[data-focus-key="${CSS.escape(saved.key)}"]`);
  if (!target) return;
  savedFocus.delete(scope);
  window.scrollTo({ top: saved.scrollY, behavior: 'instant' });
  target.focus({ preventScroll: true });
  target.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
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

    if (e.key === 'Escape') {
      if (editing && active instanceof HTMLElement) {
        active.blur();
        e.preventDefault();
        return;
      }
      if (handlers.onBack()) {
        e.preventDefault();
      }
      return;
    }

    if (e.key === 'Backspace' && !editing) {
      if (handlers.onBack()) {
        e.preventDefault();
      }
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
      case 'ArrowLeft':
        if (moveSpatialFocus('left')) e.preventDefault();
        break;
      case 'ArrowRight':
        if (moveSpatialFocus('right')) e.preventDefault();
        break;
      case 'ArrowUp':
        if (moveSpatialFocus('up')) e.preventDefault();
        break;
      case 'ArrowDown':
        if (moveSpatialFocus('down')) e.preventDefault();
        break;
      case 'Enter':
        if (active instanceof HTMLElement && active.getAttribute('data-focusable') === 'true' && active.tagName !== 'BUTTON') {
          active.click();
          e.preventDefault();
        }
        break;
    }
  }

  window.addEventListener('keydown', onKeyDown);
  window.addEventListener('focusin', rememberInSection);
  return () => {
    window.removeEventListener('keydown', onKeyDown);
    window.removeEventListener('focusin', rememberInSection);
  };
}
