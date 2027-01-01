import { tick } from 'svelte';
import { api } from './api.ts';

const OPEN = 640;
const CLOSE = 520;
/** How long the screen left fades (App.svelte). */
const FADE = 180;
const OUT = 'cubic-bezier(0.25, 1, 0.5, 1)';
/** A spring that stops without a bounce, by its rate per second. */
const spring = (ms: number, rate: number) => {
  const at = (t: number) => 1 - (1 + t) * Math.exp(-t);
  const end = (ms * rate) / 1000;
  return `linear(${Array.from({ length: 25 }, (_, i) => (at((end * i) / 24) / at(end)).toFixed(4)).join()})`;
};
const LIFT = spring(OPEN, 13);
const LAND = spring(CLOSE, 15);
/** How far a lane sinks under a title whose picture is behind them already. */
const SUNK = 'translateY(6rem)';

/** The picture on its way between a card and the whole screen, and what ends its way. */
let shot: HTMLElement | undefined;
let land: (() => void) | undefined;
/** The title being opened, until its page has its words: where its lettering stood, `ratio` the shape of that one. */
let coming: { at: number; flies: boolean; logo?: HTMLElement; ratio: number; was?: ReturnType<typeof lettering> } | undefined;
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
  const frame = card?.querySelector<HTMLElement>(':is(.frame, .scene)');
  const img = frame?.querySelector('img');
  if (!frame || !img?.naturalWidth || img.style.display === 'none') return null;
  return { img, leans: frame.parentElement!, box: frame.getBoundingClientRect(), round: parseFloat(getComputedStyle(frame).borderTopLeftRadius) };
}

/**
 * Opens a card's frame onto the whole screen, or closes it back: the one picture that moves, over the screen of the card
 * which stays where it is and darkens. The card's own picture gives way to the title's as it leaves. The frame is cut by
 * two boxes sliding against each other: transforms and opacity alone move, and nothing is drawn on the way.
 */
function travel(titleId: number, { img, leans, box, round }: NonNullable<ReturnType<typeof pictureOf>>, back: boolean) {
  land?.();
  const page = level();
  const fall = document.querySelector<HTMLElement>('.backdrop > .fall');
  if (!page || !fall?.offsetWidth) return;
  // the head of the screen, even where the backdrop has scrolled away with a page
  const [w, h] = [fall.offsetWidth, fall.offsetHeight];
  // the screen and the corners the frame ends past it by, over the card: it has the card's height, or its width, and one
  // of x and y is none, so that the two boxes cut round corners
  const s = Math.max((box.width - 2 * round) / w, (box.height - 2 * round) / h);
  const past = round / s;
  const x = w / 2 + past - box.width / s / 2;
  const y = h / 2 + past - box.height / s / 2;
  // what the frame holds fills it over the card and is the screen at the end: its corners leave it square on the way
  const fill = 1 + 2 * past * Math.max(1 / w, 1 / h);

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
  const on = Math.max(box.width / nw, box.height / nh) / s / fill;
  const [ow, oh] = [nw * over, nh * over];
  const [ox, oy] = [(w - ow) / 2, (h - oh) * 0.22];
  own.style.cssText = `left: ${ox}px; top: ${oy}px; width: ${ow}px; height: ${oh}px`;

  const [dark, whole, right, left, view, held] = Array.from({ length: 6 }, () => document.createElement('div'));
  const shade = fall.cloneNode() as HTMLElement;
  held.append(own);
  view.append(wide, held, shade);
  left.append(view);
  right.append(left);
  whole.append(right);
  shot = document.createElement('div');
  shot.className = 'shot';
  shot.append(dark, whole);
  const size = (el: HTMLElement, at: number, width: number, height: number) => (el.style.cssText = `left: ${at}px; top: ${at}px; width: ${width}px; height: ${height}px; border-radius: ${past}px`);
  size(right, -past, w + 2 * past, h + 2 * past);
  size(left, 0, w + 2 * past, h + 2 * past);
  view.style.cssText = `left: ${past}px; top: ${past}px; width: ${w}px; height: ${h}px`;
  whole.style.cssText = `width: ${w}px; height: ${h}px; overflow: visible`;
  dark.className = 'dark';

  // all end as one: what they left stands until the shot goes
  const move = (el: HTMLElement, from: string) => {
    el.style.setProperty('--from', from);
    el.style.animation = back ? `shrink ${CLOSE}ms ${LAND} both` : `grow ${OPEN}ms ${LIFT} both`;
  };
  move(right, `translate(${-x}px, ${-y}px)`);
  move(left, `translate(${2 * x}px, ${2 * y}px)`);
  move(view, `translate(${(w * (1 - fill)) / 2 - x}px, ${(h * (1 - fill)) / 2 - y}px) scale(${fill})`);
  move(own, `translate(${(w - nw * on) / 2 - ox}px, ${(h - nh * on) / 2 - oy}px) scale(${on / over})`);
  dark.style.animation = back ? `melt ${CLOSE * 0.8}ms linear both` : `appear ${OPEN * 0.4}ms linear both`;
  shade.style.animation = back ? `melt ${CLOSE * 0.4}ms linear both` : `appear ${OPEN * 0.5}ms linear 60ms both`;
  if (back) held.style.animation = `appear ${CLOSE * 0.3}ms linear ${CLOSE * 0.2}ms both`;
  // only once there is what it gives way to
  else void wide.decode().then(() => (held.style.animation = `melt ${OPEN * 0.24}ms linear 30ms both`), () => {});

  const stage = page.parentElement!;
  const ground = fall.parentElement!;
  const was = !ground.matches('.on') ? 'bare' : ground.matches('.soft') ? 'soft' : 'over';
  stage.dataset.flies = back ? 'back' : was;
  leans.style.opacity = '0';
  // over the screen of the cards, whatever that one stacks, and under the words of the title's page
  if (back) {
    page.style.isolation = 'isolate';
    page.after(shot);
  } else page.before(shot);

  const flown = shot;
  land = () => {
    land = undefined;
    leans.style.removeProperty('opacity');
    page.style.removeProperty('isolation');
    const same = back || [...ground.querySelectorAll('.in img')].some((shown) => (shown as HTMLImageElement).src === wide.src);
    // what it covers comes under it at once, then it goes: a picture still read fades in from it
    stage.dataset.flies = 'down';
    const down = () => {
      if (stage.dataset.flies === 'down') delete stage.dataset.flies;
      if (same) flown.remove();
      else play(flown, 'melt 250ms linear both', 'none', () => flown.remove());
    };
    if (back) down();
    else requestAnimationFrame(() => requestAnimationFrame(down));
  };
  move(whole, `translate(${box.left + round - x * s}px, ${box.top + round - y * s}px) scale(${s})`);
  whole.onanimationend = (e) => e.target === whole && shot === flown && land?.();
}

/** What a title's lane of the home holds while the picture behind it is the title's: nothing has to come out of its card.
 *  The lane itself stays in place, which tells the home where the page is scrolled. */
const laneOf = (titleId: number, behindId: number | null) =>
  behindId === titleId && level()?.querySelector('.hero') ? cardOf(titleId)?.closest('.lane')?.firstElementChild as HTMLElement | undefined : undefined;

/** Called as a title is opened, before its page is: `behindId` is the title behind the screen left. */
export async function opening(titleId: number, behindId: number | null): Promise<void> {
  giveBack();
  if (still()) return;
  const card = cardOf(titleId);
  const lane = laneOf(titleId, behindId);
  const from = lane ? null : pictureOf(card);
  const logo = card?.querySelector<HTMLElement>('.logo') ?? (behindId === titleId ? level()?.querySelector<HTMLElement>('.hero .logo') : null);
  const drawn = logo?.querySelector('img');
  const ratio = drawn ? drawn.naturalWidth / drawn.naturalHeight : 1;
  coming = { at: performance.now(), ratio, flies: !!from, ...(logo && ratio > 0 && { logo, was: lettering(logo, ratio) }) };
  await tick();
  if (from) return travel(titleId, from, false);
  if (lane) return play(lane, `shrink ${FADE}ms ease-in both`, SUNK);
  // no card to grow from: the picture comes forward by itself
  const backdrop = document.querySelector<HTMLElement>('.backdrop');
  if (backdrop) play(backdrop, `grow ${OPEN}ms ${OUT}`, 'scale(1.1)');
}

/** Called as a title's page is left, once the remote is back on its card: `behindId` is behind the screen come back to. */
export async function closing(titleId: number, behindId: number | null): Promise<void> {
  coming = undefined;
  giveBack();
  land?.();
  if (still()) return;
  // the screen it is on is shown first
  await tick();
  const lane = laneOf(titleId, behindId);
  if (lane) return play(lane, `grow ${CLOSE}ms ${LAND}`, SUNK);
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
  // on the picture once it is under them
  const wait = from.flies ? 230 : 110;
  const rise = (el: HTMLElement, i: number, by = 'translateY(1.25rem)') =>
    play(el, `arrive 420ms ${OUT} ${Math.max(0, wait + 40 * i - spent)}ms backwards`, by);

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
