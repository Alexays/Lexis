import { tick } from 'svelte';

const OPEN = 600;
const CLOSE = 430;
const OUT = 'cubic-bezier(0.25, 1, 0.5, 1)';

/** The picture on its way between a card and the whole screen. */
let shot: HTMLElement | undefined;
/** The title being opened, until its page has its words. */
let coming: { at: number; logo: HTMLElement | null } | undefined;

const still = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
const level = () => document.querySelector<HTMLElement>('.level:not([hidden])');

/** The card of a title on the screen shown, the one under the remote first. */
function cardOf(titleId: number): HTMLElement | undefined {
  const cards = [...(level()?.querySelectorAll<HTMLElement>(`[data-title="${titleId}"]`) ?? [])];
  return (
    cards.find((card) => card === document.activeElement) ??
    cards.find((card) => {
      const { top, bottom, left, right } = card.getBoundingClientRect();
      return bottom > 0 && right > 0 && top < innerHeight && left < innerWidth;
    })
  );
}

/** The picture a card shows, and where. */
function pictureOf(card: HTMLElement | undefined) {
  const frame = card?.querySelector<HTMLElement>(card.matches('.open') ? '.view' : ':is(.frame, .scene)');
  const img = frame?.querySelector('img');
  if (!frame || !img?.naturalWidth || img.style.display === 'none') return null;
  return { img, box: frame.getBoundingClientRect(), round: parseFloat(getComputedStyle(frame).borderTopLeftRadius) };
}

/**
 * Moves a copy of a card's picture between its card and the backdrop, whose shade it takes on. Its frame is cut by two
 * boxes sliding against each other: transforms and opacity alone move, and nothing is drawn on the way.
 */
function travel({ img, box, round }: NonNullable<ReturnType<typeof pictureOf>>, back: boolean) {
  shot?.remove();
  const page = level();
  const fall = document.querySelector('.backdrop > .fall');
  const to = fall?.getBoundingClientRect();
  if (!page || !fall || !to?.width) return;
  const s = Math.max(box.width / to.width, box.height / to.height);
  const x = (to.width - box.width / s) / 2;
  const y = (to.height - box.height / s) / 2;

  const copy = new Image();
  copy.crossOrigin = 'anonymous';
  copy.src = img.src;
  const moved = Array.from({ length: 4 }, () => document.createElement('div'));
  moved.reduce((inner, outer) => (outer.append(inner), outer));
  const shade = fall.cloneNode() as HTMLElement;
  moved[0].append(copy, shade);
  const [, right, left, whole] = moved;
  right.style.borderRadius = left.style.borderRadius = `${round / s}px`;
  whole.className = 'shot';
  whole.style.cssText = `left: ${to.left}px; top: ${to.top}px; width: ${to.width}px; height: ${to.height}px`;

  const timing: KeyframeAnimationOptions = {
    duration: back ? CLOSE : OPEN,
    easing: back ? 'cubic-bezier(0.35, 0, 0.35, 1)' : OUT,
    direction: back ? 'reverse' : 'normal',
    fill: 'both',
  };
  const from = [
    `translate(${-x}px, ${-y}px)`,
    `translate(${2 * x}px, ${2 * y}px)`,
    `translate(${-x}px, ${-y}px)`,
    `translate(${box.left - to.left - x * s}px, ${box.top - to.top - y * s}px) scale(${s})`,
  ];
  moved.forEach((el, i) => el.animate([{ transform: from[i] }, { transform: 'none' }], timing));
  shade.animate([{ opacity: 0 }, { opacity: 1 }], timing);
  // the backdrop's own picture ends as the backdrop, but for its corners; a poster gives way to it on the way
  const [held, gone] = img.naturalWidth > img.naturalHeight ? [back ? 1 : 0.6, 1] : [0.1, 0.5];
  whole.animate([{ opacity: 1 }, { opacity: 1, offset: held }, { opacity: held === 1 ? 1 : 0, offset: gone }, { opacity: held === 1 ? 1 : 0 }], { ...timing, easing: 'linear' }).onfinish = () => {
    whole.remove();
    page.style.removeProperty('isolation');
  };
  shot = whole;
  // over the screen of the cards, whatever that one stacks, and under the words of the title's page
  if (back) {
    page.style.isolation = 'isolate';
    page.after(whole);
  } else page.before(whole);
}

/** Called as a title is opened, before its page is: `behindId` is the title behind the screen left. */
export async function opening(titleId: number, behindId: number | null): Promise<void> {
  if (still()) return;
  const card = cardOf(titleId);
  const from = pictureOf(card);
  const logo = card?.querySelector<HTMLElement>('.logo') ?? (behindId === titleId ? level()?.querySelector<HTMLElement>('.hero .logo') : null) ?? null;
  coming = { at: performance.now(), logo };
  await tick();
  if (from) travel(from, false);
  // no card to grow from: the picture comes forward by itself
  else document.querySelector('.backdrop')?.animate([{ transform: 'scale(1.1)' }, { transform: 'none' }], { duration: OPEN, easing: OUT });
}

/** Called as a title's page is left, once the remote is back on its card. */
export async function closing(titleId: number): Promise<void> {
  coming = undefined;
  shot?.remove();
  if (still()) return;
  // the card opens under the remote first
  await tick();
  const to = pictureOf(cardOf(titleId));
  if (to) travel(to, true);
}

/** Where a title's lettering stands, and how large it is drawn: by the width of its picture, or its type. */
function lettering(logo: HTMLElement, ratio: number) {
  const { left, bottom, width, height } = logo.getBoundingClientRect();
  const name = logo.querySelector('.title');
  return { left, bottom, size: name ? parseFloat(getComputedStyle(name).fontSize) : Math.min(width, height * ratio) };
}

/** The words of a title's page as it opens: its lettering glides from where it was, the rest rises line by line. */
export function arrives(head: HTMLElement): void {
  const from = coming;
  coming = undefined;
  if (!from) return;
  const spent = performance.now() - from.at;
  // read late, it fades in as any screen does
  if (spent > OPEN) return;
  const rise = (el: Element, i: number, by = 'translateY(2.125rem)') =>
    el.animate([{ opacity: 0, transform: by }, { opacity: 1, transform: 'none' }], { duration: 380, delay: Math.max(0, 135 + 55 * i - spent), easing: OUT, fill: 'backwards' });
  // its lines come one by one, in place of its fade
  head.animate([{ opacity: 1 }, { opacity: 1 }], 250);

  const [logo, ...lines] = [...head.querySelectorAll('.words > *, .seasons')] as HTMLElement[];
  const drawn = from.logo?.querySelector('img');
  if (from.logo && (!drawn || drawn.naturalWidth)) {
    const ratio = drawn ? drawn.naturalWidth / drawn.naturalHeight : 1;
    const was = lettering(from.logo, ratio);
    const box = lettering(logo, ratio);
    logo.style.transformOrigin = 'left bottom';
    logo.animate([{ transform: `translate(${was.left - box.left}px, ${was.bottom - box.bottom}px) scale(${was.size / box.size})` }, { transform: 'none' }], { duration: OPEN - spent, easing: OUT });
    from.logo!.style.visibility = 'hidden';
    setTimeout(() => from.logo!.style.removeProperty('visibility'), OPEN);
  } else rise(logo, 0);
  lines.forEach((line, i) => rise(line, i + 1));
  const rail = head.querySelector('.episodes');
  if (rail) rise(rail, lines.length + 1, 'translateX(5.625rem)');
}
