<script module lang="ts">
  import { SvelteMap } from 'svelte/reactivity';
  import { api } from '../lib/api.ts';
  import { isDark } from '../lib/light.ts';
  import type { Channel, Programme } from '../lib/types.ts';

  export { logo, star };

  // the logos drawn in ink too dark for a dark tile, and when those that did not come were asked for: a row drawn
  // again later asks again
  const dark = new SvelteMap<string, boolean>();
  const missed = new SvelteMap<string, number>();
  const AGAIN = 60_000;

  /** What is on and what comes next at `at`, which the list may have been read before. */
  export function airing({ now, next }: Channel, at: number): { on: Programme | null; then: Programme | null } {
    const left = [now, next].filter((p) => p && at < p.stop);
    const on = left[0] && (left[0] === now || left[0].start <= at) ? left.shift() : null;
    return { on: on ?? null, then: left[0] ?? null };
  }

  /** How far a programme is, in percent. */
  export const gone = ({ start, stop }: Programme, at: number) => Math.min(100, Math.max(0, (100 * (at - start)) / (stop - start)));
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { clock, say } from '../lib/liveWords.ts';
  import type { Lang } from '../lib/types.ts';
  import Icon from './Icon.svelte';

  interface Props {
    lang: Lang;
    channels: Channel[];
    /** The channel watched last: marked, and where the remote starts. */
    current: string | null;
    /** The time in unix seconds, for what is on. */
    now: number;
    onPick: (channel: Channel) => void;
    /** The row the remote has stood on for a while, or leaves the list from. */
    onRest?: (channel: Channel) => void;
    /** Puts a star at the end of each row. */
    onKeep?: (channel: Channel) => void;
    /** The stars that are not as in `channels`, by channel. */
    stars?: Record<string, boolean>;
    /** Drawn over the picture, scrolled by itself, the remote on it as it opens. */
    over?: boolean;
  }

  let { lang, channels, current, now, onPick, onRest, onKeep, stars = {}, over = false }: Props = $props();

  // in rem, as every length: a row, and the heading some have above them
  const narrow = new MediaQuery('max-width: 900px');
  let row = $derived(narrow.current ? 8.5 : 6.5);
  const HEAD = 5;

  let list = $state<HTMLElement>();
  // the row the remote is on, or was left on
  let at = $state(0);
  let from = $state(0);
  let to = $state(-1);

  // where each row starts, and the headings: the favourites', then one wherever the group changes
  let plan = $derived.by(() => {
    const heads = new Map<number, string>();
    const tops: number[] = [];
    let y = 0;
    let above: Channel | undefined;
    for (const c of channels) {
      if (above ? above.favourite !== c.favourite || (!c.favourite && above.group !== c.group) : c.favourite || c.group !== null) {
        heads.set(tops.length, c.favourite ? say(lang, 'live.favourites') : (c.group ?? say(lang, 'live.others')));
        y += HEAD;
      }
      tops.push(y);
      y += row;
      above = c;
    }
    return { heads, tops, height: y };
  });

  // Only the rows a screen away are in the page, and those an arrow goes to, ahead of a page still scrolling. Each is a
  // place in the list, not a channel: whatever the order becomes, the remote stays where it is.
  let rows = $derived.by(() => {
    const near = new Set([at - 1, at, at + 1]);
    for (let i = from; i <= to; i++) near.add(i);
    return [...near].filter((i) => channels[i]).sort((a, b) => a - b);
  });

  function look() {
    const box = list?.getBoundingClientRect();
    if (!box?.height) return;
    const rem = box.height / plan.height;
    const rowAt = (y: number) => {
      let low = 0;
      let high = plan.tops.length - 1;
      while (low < high) {
        const mid = (low + high + 1) >> 1;
        if (plan.tops[mid] <= y) low = mid;
        else high = mid - 1;
      }
      return low;
    };
    from = rowAt((-box.top - innerHeight) / rem);
    to = rowAt((-box.top + 2 * innerHeight) / rem);
  }

  // the headings that came or went above the remote move no row under it
  let before: number[] = [];
  $effect(() => {
    const { tops, height } = plan;
    untrack(() => {
      at = Math.min(at, tops.length - 1);
      const moved = tops[at] - (before[at] ?? tops[at]);
      before = tops;
      if (moved && list) window.scrollBy({ top: (moved * list.clientHeight) / height, behavior: 'instant' });
      look();
    });
  });

  const REST = 150;
  let resting = 0;

  function rested() {
    clearTimeout(resting);
    resting = 0;
    onRest?.(channels[at]);
  }

  function stand(i: number) {
    at = i;
    clearTimeout(resting);
    resting = window.setTimeout(rested, REST);
  }

  const glide = () => (matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth');

  // one the remote lands on is brought to the screen; from afar at once, never through the thousands between
  function landed(e: FocusEvent, i: number) {
    stand(i);
    const el = e.currentTarget as HTMLElement;
    const { top, bottom } = el.getBoundingClientRect();
    if (!el.matches(':focus-visible') || (bottom > 0 && top < innerHeight)) return;
    const near = bottom > -innerHeight && top < 2 * innerHeight;
    el.scrollIntoView({ block: 'center', behavior: near ? glide() : 'instant' });
    look();
  }

  async function go(i: number, behavior: ScrollBehavior) {
    at = i;
    await tick();
    const el = list?.querySelector<HTMLElement>('.row[aria-current]');
    el?.focus({ preventScroll: true });
    el?.scrollIntoView({ block: 'center', behavior });
  }

  // the remote starts on the channel watched last, and is taken to it once another one was watched
  let last = $derived(current);
  $effect.pre(() => {
    const id = last;
    untrack(() => {
      const i = Math.max(0, channels.findIndex((c) => c.id === id));
      if (list?.contains(document.activeElement) || (over && !list)) return void go(i, 'instant');
      at = i;
      rested();
    });
  });

  // CH+ and CH- turn a page
  function onKeyDown(e: KeyboardEvent) {
    const way = { PageUp: -1, PageDown: 1 }[e.key];
    if (!way || !list) return;
    e.preventDefault();
    e.stopPropagation();
    const page = Math.floor((innerHeight * plan.height) / list.clientHeight / row) - 1;
    void go(Math.max(0, Math.min(channels.length - 1, at + way * page)), glide());
  }
</script>

<svelte:window onscrollcapture={look} onresize={look} />

{#snippet star(on: boolean)}
  <svg class="star" class:on viewBox="0 0 24 24" aria-hidden="true">
    <path d="M12 3.2l2.7 5.5 6 .9-4.35 4.2 1.05 6L12 17l-5.4 2.8 1.05-6L3.3 9.6l6-.9z" />
  </svg>
{/snippet}

{#snippet logo(channel: Channel)}
  <span class="tile" class:pale={dark.get(channel.id)} aria-hidden="true">
    {#if channel.logo && Date.now() - (missed.get(channel.id) ?? 0) > AGAIN}
      {#key channel.id}
        <img
          src={api.artworkUrl('channel', channel.id)}
          alt=""
          crossorigin="anonymous"
          decoding="async"
          onload={(e) => isDark(e.currentTarget as HTMLImageElement) && dark.set(channel.id, true)}
          onerror={() => missed.set(channel.id, Date.now())}
        />
      {/key}
    {:else}
      {(channel.name.match(/[\p{L}\p{N}]+/gu) ?? []).slice(0, 2).map((w) => [...w][0]).join('').toUpperCase()}
    {/if}
  </span>
{/snippet}

<div class="channels" class:over>
  <div
    class="list"
    role="none"
    data-focus-section="current"
    style:height={`${plan.height}rem`}
    bind:this={list}
    onkeydown={onKeyDown}
    onfocusout={(e) => resting && !list?.contains(e.relatedTarget as Node | null) && rested()}
  >
    {#each rows as i (i)}
      {@const channel = channels[i]}
      {@const { on, then } = airing(channel, now)}
      <div class="line" style:top={`${plan.tops[i]}rem`} style:height={`${row}rem`}>
        {#if plan.heads.has(i)}<h2 class="t-row-title">{plan.heads.get(i)}</h2>{/if}
        <button
          type="button"
          class="row lit"
          aria-current={i === at || undefined}
          onclick={() => onPick(channel)}
          onfocus={(e) => landed(e, i)}
          onpointerenter={(e) => e.pointerType === 'mouse' && stand(i)}
        >
          {@render logo(channel)}
          <span class="about">
            <span class="words" class:bare={!on}>
              <span class="name">
                {#if channel.id === current}<Icon name="play" />{/if}
                {channel.name}
              </span>
              <span class="on">{on ? on.title : channel.group}</span>
            </span>
            {#if on || then}
              <span class="when t-tabular">
                {#if on}
                  <span class="bar"><span style:width={`${gone(on, now)}%`}></span></span>
                  <span>{say(lang, 'live.until', { time: clock(lang, on.stop) })}</span>
                {/if}
                {#if then}<span class="then">{say(lang, 'live.next', { title: then.title })}</span>{/if}
              </span>
            {/if}
          </span>
        </button>
        {#if onKeep}
          {@const kept = stars[channel.id] ?? channel.favourite}
          <button
            type="button"
            class="keep round lit"
            aria-label={say(lang, kept ? 'live.drop' : 'live.keep')}
            onfocus={() => stand(i)}
            onclick={() => ((at = i), onKeep(channel))}
          >
            {@render star(kept)}
          </button>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .over {
    height: 100%;
    overflow-y: auto;
    scrollbar-width: none;
  }

  .list {
    position: relative;
    /* its rows are held in place by hand */
    overflow-anchor: none;
  }

  .line {
    position: absolute;
    left: 0;
    right: 0;
    display: flex;
    align-items: center;
  }

  h2 {
    position: absolute;
    bottom: 100%;
    left: 0;
    right: 0;
    margin: 0;
    padding: 0 1rem 0.75rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .row {
    --focus-wide: 1.015;
    flex: 1;
    min-width: 0;
    height: calc(100% - 0.5rem);
    display: flex;
    align-items: center;
    gap: var(--s24);
    padding: 0 1.5rem 0 1rem;
    border-radius: var(--radius-row);
    text-align: left;
  }

  .row[aria-current] {
    background: rgb(255 255 255 / 0.08);
  }

  .tile {
    flex: none;
    display: grid;
    /* a row of its own height would be as tall as a square logo */
    grid-template: 100% / 100%;
    place-items: center;
    --w: var(--tile, 7.5rem);
    width: var(--w);
    height: calc(var(--w) * 0.6);
    padding: calc(var(--w) * 0.07) calc(var(--w) * 0.1);
    border-radius: calc(var(--w) * 0.075);
    background: var(--bg-2);
    font-family: var(--font-display);
    font-size: calc(var(--w) * 0.23);
    font-weight: 700;
    color: var(--text-muted);
  }

  .pale {
    background: #e4e6eb;
  }

  .tile img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  .about {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--s24);
  }

  .words {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.1875rem;
  }

  .name,
  .on,
  .then {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* of the row's own colour, dark once the remote turns it white */
  .name,
  .when {
    font-size: var(--type-label);
    font-weight: 500;
    opacity: 0.72;
  }

  .name {
    --icon: 0.7em;
  }

  .on,
  .bare .name {
    font-size: var(--type-body);
    font-weight: 600;
    letter-spacing: -0.018em;
    opacity: 1;
  }

  .bare .on {
    font-size: var(--type-label);
    font-weight: 500;
    letter-spacing: 0;
    opacity: 0.72;
  }

  .when {
    flex: none;
    width: 34%;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 0.375rem 0.875rem;
  }

  .then {
    grid-column: 1 / -1;
  }

  .bar {
    position: relative;
    height: 0.3125rem;
    border-radius: 0.1875rem;
    background: rgb(128 132 142 / 0.45);
    overflow: hidden;
  }

  .bar span {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: currentColor;
  }

  .keep {
    flex: none;
    width: 4.5rem;
    height: 4.5rem;
    margin-left: 0.5rem;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }

  .star {
    width: var(--icon, 1.75rem);
    height: var(--icon, 1.75rem);
    fill: none;
    stroke: currentColor;
    stroke-width: 1.9;
    stroke-linejoin: round;
  }

  .star.on {
    fill: currentColor;
  }

  .keep:has(.on) {
    color: var(--white);
  }

  /* what is left of a programme under its title, and no panel telling more of a row */
  @media (max-width: 900px) {
    .row[aria-current] {
      background: none;
    }

    .about {
      flex-direction: column;
      align-items: stretch;
      gap: 0.375rem;
    }

    .words {
      flex: none;
    }

    .when {
      width: auto;
      grid-template-columns: auto minmax(0, 1fr);
    }

    .then {
      grid-column: auto;
    }

    .bar {
      order: 1;
      grid-column: 1 / -1;
    }
  }

  @media (max-width: 600px) {
    .list {
      margin-left: -1rem;
    }

    .row {
      gap: 1.25rem;
      padding-right: 0.5rem;
    }

    .keep {
      margin: 0 -1.25rem 0 0;
    }
  }
</style>
