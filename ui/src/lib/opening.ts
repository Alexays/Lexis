import { tick } from 'svelte';
import { api } from './api.ts';

const OPEN = 600;
const CLOSE = 430;
/** How long the screen left fades (App.svelte). */
const FADE = 180;
const OUT = 'cubic-bezier(0.25, 1, 0.5, 1)';
/** A picture leaves its card as a hand would lift it: slower at first than the words come. */
const LIFT = 'cubic-bezier(0.32, 0.72, 0, 1)';

/** The picture on its way between a card and the whole screen. */
let shot: HTMLElement | undefined;
/** The title being opened, until its page has its words: where its lettering stood, `ratio` the shape of that one. */
let coming: { at: number; logo?: HTMLElement; ratio: number; was?: ReturnType<typeof lettering> } | undefined;
/** The lettering that glides away, hidden where it stood. */
let taken: HTMLElement | undefined;

const still = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
const level = () => document.querySelector<HTMLElement>('.level:not([hidden])');

/** Plays animations of theme.css once: the engine plays those of style, and not a script's, off the page's thread. */
function play(el: HTMLElement, animation: string, from = 'none', done = () => {}) {
  el.style.setProperty('--from', from);
  el.style.animation = animation;
  el.addEventListener('animationend', function end(e) {
    if (e.target !== el) return;
    el.removeEventListener('animationend', end);
    // and not again each time its screen comes back
    el.style.animation = 'none';
    done();
  });
}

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
 * Opens a card's frame onto the backdrop, or closes it back. The picture of the card is there as the card shows it, grows
 * with the frame and melts into the backdrop, whose shade comes with it. The frame is cut by two boxes sliding against
 * each other: transforms and opacity alone move, and nothing is drawn on the way.
 */
function travel(titleId: number, { img, box, round }: NonNullable<ReturnType<typeof pictureOf>>, back: boolean) {
  shot?.remove();
  const page = level();
  const fall = document.querySelector<HTMLElement>('.backdrop > .fall');
  if (!page || !fall?.offsetWidth) return;
  // the head of the screen, even where the backdrop has scrolled away with a page
  const [w, h] = [fall.offsetWidth, fall.offsetHeight];
  const s = Math.max(box.width / w, box.height / h);
  const x = (w - box.width / s) / 2;
  const y = (h - box.height / s) / 2;

  const picture = (src: string) => {
    const copy = new Image();
    copy.crossOrigin = 'anonymous';
    // drawn with its first frame, not after
    copy.decoding = 'sync';
    copy.src = src;
    return copy;
  };
  const wide = picture(api.artworkUrl('backdrop', titleId));
  const own = picture(img.src);
  // whole, for the frame cuts it: it covers the card at one end, and the screen as the backdrop does at the other
  const [nw, nh] = [img.naturalWidth, img.naturalHeight];
  const over = Math.max(w / nw, h / nh);
  const on = Math.max(box.width / nw, box.height / nh) / s;
  const [ow, oh] = [nw * over, nh * over];
  const [ox, oy] = [(w - ow) / 2, (h - oh) * 0.22];
  own.style.cssText = `left: ${ox}px; top: ${oy}px; width: ${ow}px; height: ${oh}px`;

  const moved = Array.from({ length: 4 }, () => document.createElement('div'));
  moved.reduce((inner, outer) => (outer.append(inner), outer));
  const shade = fall.cloneNode() as HTMLElement;
  const held = document.createElement('div');
  held.append(own);
  moved[0].append(wide, held, shade);
  const [, right, left, whole] = moved;
  right.style.borderRadius = left.style.borderRadius = `${round / s}px`;
  whole.className = 'shot';
  whole.style.cssText = `left: 0; top: 0; width: ${w}px; height: ${h}px`;

  const time = back ? CLOSE : OPEN;
  const timing = back ? `${CLOSE}ms cubic-bezier(0.35, 0, 0.35, 1) reverse both` : `${OPEN}ms ${LIFT} both`;
  play(right, `grow ${timing}`, `translate(${2 * x}px, ${2 * y}px)`);
  play(moved[0], `grow ${timing}`, `translate(${-x}px, ${-y}px)`);
  play(left, `grow ${timing}`, `translate(${-x}px, ${-y}px)`);
  play(own, `grow ${timing}`, `translate(${(w - nw * on) / 2 - ox}px, ${(h - nh * on) / 2 - oy}px) scale(${on / over})`);
  play(shade, `appear ${timing}`);
  // only once there is what it melts into
  const melt = () => (held.style.animation = `melt ${time * 0.3}ms linear ${back ? `${time * 0.5}ms reverse` : ''} both`);
  if (back && [...document.querySelectorAll<HTMLImageElement>('.backdrop .in img')].some((shown) => shown.src === wide.src)) melt();
  else if (!back) void wide.decode().then(melt, () => {});
  whole.onanimationend = (e) => {
    if (e.target !== whole || e.animationName !== 'grow') return;
    whole.remove();
    if (shot === whole) page.style.removeProperty('isolation');
  };
  whole.style.setProperty('--from', `translate(${box.left - x * s}px, ${box.top - y * s}px) scale(${s})`);
  // on the screen it is the backdrop, but for what its page makes of that one
  whole.style.animation = `grow ${timing}, settle ${time}ms linear ${back ? 'reverse ' : ''}both`;
  shot = whole;
  // over the screen of the cards, whatever that one stacks, and under the words of the title's page
  if (back) {
    page.style.isolation = 'isolate';
    page.after(whole);
  } else page.before(whole);
}

/** Called as a title is opened, before its page is: `behindId` is the title behind the screen left. */
export async function opening(titleId: number, behindId: number | null): Promise<void> {
  giveBack();
  if (still()) return;
  const card = cardOf(titleId);
  const from = pictureOf(card);
  const logo = card?.querySelector<HTMLElement>('.logo') ?? (behindId === titleId ? level()?.querySelector<HTMLElement>('.hero .logo') : null);
  const drawn = logo?.querySelector('img');
  const ratio = drawn ? drawn.naturalWidth / drawn.naturalHeight : 1;
  coming = { at: performance.now(), ratio, ...(logo && ratio > 0 && { logo, was: lettering(logo, ratio) }) };
  await tick();
  if (from) return travel(titleId, from, false);
  // no card to grow from: the picture comes forward by itself
  const backdrop = document.querySelector<HTMLElement>('.backdrop');
  if (backdrop) play(backdrop, `grow ${OPEN}ms ${OUT}`, 'scale(1.1)');
}

/** Called as a title's page is left, once the remote is back on its card. */
export async function closing(titleId: number): Promise<void> {
  coming = undefined;
  giveBack();
  shot?.remove();
  if (still()) return;
  // the card opens under the remote first
  await tick();
  const to = pictureOf(cardOf(titleId));
  if (to) travel(titleId, to, true);
}

function giveBack() {
  taken?.style.removeProperty('visibility');
  taken = undefined;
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
  // its lines come one by one, in place of its fade
  head.style.animationDuration = '1ms';
  setTimeout(() => head.style.removeProperty('animation-duration'), OPEN);
  const rise = (el: HTMLElement, i: number, by = 'translateY(2.125rem)') =>
    play(el, `arrive 380ms ${OUT} ${Math.max(0, 135 + 55 * i - spent)}ms backwards`, by);

  const [logo, ...lines] = [...head.querySelectorAll<HTMLElement>('.words > *, .seasons')];
  if (from.logo && from.was) {
    const box = lettering(logo, from.ratio);
    logo.style.transformOrigin = 'left bottom';
    play(logo, `grow ${OPEN - spent}ms ${OUT}`, `translate(${from.was.left - box.left}px, ${from.was.bottom - box.bottom}px) scale(${from.was.size / box.size})`);
    taken = from.logo;
    taken.style.visibility = 'hidden';
    setTimeout(giveBack, FADE);
  } else rise(logo, 0);
  lines.forEach((line, i) => rise(line, i + 1));
  const rail = head.querySelector<HTMLElement>('.episodes');
  if (rail) rise(rail, lines.length + 1, 'translateX(5.625rem)');
}
