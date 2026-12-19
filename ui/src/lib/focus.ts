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

function isVisible(el: HTMLElement): boolean {
  const rect = el.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return false;
  const style = window.getComputedStyle(el);
  return style.visibility !== 'hidden' && style.display !== 'none';
}

export function moveSpatialFocus(direction: Direction, root: ParentNode = document): boolean {
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const nodes = Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    (el) => el !== active && isVisible(el),
  );
  if (nodes.length === 0) return false;

  if (!active || active === document.body) {
    nodes[0].focus({ preventScroll: false });
    return true;
  }

  const originRect = active.getBoundingClientRect();
  const candidates: SpatialCandidate<HTMLElement>[] = nodes.map((item) => {
    const r = item.getBoundingClientRect();
    return {
      item,
      rect: {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
        width: r.width,
        height: r.height,
      },
    };
  });

  const next = pickBestCandidate(
    {
      left: originRect.left,
      top: originRect.top,
      right: originRect.right,
      bottom: originRect.bottom,
      width: originRect.width,
      height: originRect.height,
    },
    candidates,
    direction,
  );

  if (!next) return false;

  next.focus({ preventScroll: true });
  next.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'smooth' });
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
  return () => window.removeEventListener('keydown', onKeyDown);
}
