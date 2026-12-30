<script module lang="ts">
  import { SvelteSet } from 'svelte/reactivity';
  import { api } from '../lib/api.ts';
  import type { Channel, Programme } from '../lib/types.ts';

  // the programmes whose picture did not come
  const none = new SvelteSet<string>();
  const TRIES = [3_000, 12_000, 48_000];

  /** Has a picture that did not come asked for again: the host may only have been busy. */
  export function missed(src: string, tries = 0) {
    none.add(src);
    if (tries === TRIES.length) return;
    setTimeout(() => {
      const again = Object.assign(new Image(), { crossOrigin: 'anonymous', src });
      again.onload = () => none.delete(src);
      again.onerror = () => missed(src, tries + 1);
    }, TRIES[tries]);
  }

  /** The picture of a programme, null where none is to be had. */
  export function pictureOf(channel: Channel, programme: Programme | null): string | null {
    const src = programme?.picture ? api.artworkUrl('programme', `${channel.id}/${programme.start}`) : null;
    return src && !none.has(src) ? src : null;
  }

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
  import ChannelLogo, { tints } from './ChannelLogo.svelte';

  interface Props {
    channel: Channel;
    /** What it is the picture of; null for the channel alone, in its colour. */
    programme: Programme | null;
    /** The time in unix seconds, which draws how far a programme on is. */
    now?: number;
    title?: string;
    /** Said in its corner. */
    hour?: string;
  }

  let { channel, programme, now, title, hour }: Props = $props();

  let src = $derived(pictureOf(channel, programme));
</script>

<!-- as wide as its button makes it, its words by its --disc -->
<span class="picture highlight" style:--own={tints.get(channel.id)?.own}>
  {#if src}
    <img {src} alt="" crossorigin="anonymous" loading="lazy" decoding="async" onerror={() => missed(src)} />
  {:else}
    <span class="face" class:low={title}><ChannelLogo {channel} bare /></span>
  {/if}
  {#if hour}<span class="hour t-tabular">{hour}</span>{/if}
  <span class="foot">
    {#if src || title}
      <span class="line">
        {#if src}<ChannelLogo {channel} />{/if}
        {#if title}<span class="title">{title}</span>{/if}
      </span>
    {/if}
    {#if programme && now}<span class="bar"><span style:width={`${gone(programme, now)}%`}></span></span>{/if}
  </span>
</span>

<style>
  .picture {
    position: relative;
    display: block;
    aspect-ratio: 16 / 9;
    border-radius: var(--radius-poster);
    overflow: hidden;
    background: rgb(var(--own, 46 49 58));
    box-shadow: var(--shadow-rest);
  }

  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .face {
    position: absolute;
    inset: 22%;
  }

  /* clear of the bar and of a title on two lines */
  .low {
    inset: 10% 22% calc(2.32 * var(--type-caption) + 2.25rem);
  }

  .foot {
    position: absolute;
    inset: auto 0 0;
    padding: 3.5rem 1rem 0.75rem;
    background: linear-gradient(to top, rgb(0 0 0 / 0.72), rgb(0 0 0 / 0.42) 55%, transparent);
  }

  .face ~ .foot {
    background: linear-gradient(to top, rgb(0 0 0 / 0.5), transparent);
  }

  .line {
    display: flex;
    align-items: center;
    gap: 0.875rem;
    min-height: 2lh;
  }

  .line + .bar {
    margin-top: 0.875rem;
  }

  .title {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    font-size: var(--type-caption);
    font-weight: 500;
    line-height: 1.16;
    letter-spacing: -0.012em;
    color: var(--white);
    text-shadow: 0 0.1rem 0.5rem rgb(0 0 0 / 0.8);
    transition: opacity var(--dur-focus) ease-out;
  }

  .hour {
    position: absolute;
    top: 0.75rem;
    right: 0.75rem;
    padding: 0.25rem 0.75rem;
    border-radius: var(--radius-badge);
    background: rgb(0 0 0 / 0.66);
    font-size: var(--type-caption);
    font-weight: 600;
    color: var(--white);
  }

  .bar {
    display: block;
    height: 0.375rem;
    border-radius: 0.1875rem;
    background: rgb(255 255 255 / 0.3);
    overflow: hidden;
  }

  .bar span {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--white);
  }
</style>
