<script module lang="ts">
  /** When the remote last reached a card that opens. */
  let moved = 0;
</script>

<script lang="ts">
  import { tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { formatDuration } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import { picture } from '../lib/picture.ts';
  import { queue } from '../lib/queue.svelte.ts';
  import type { Lang, TitleItem } from '../lib/types.ts';

  interface Props {
    item: TitleItem;
    lang: Lang;
    /** Opens into a wide picture under the remote, which says over its foot what the home does not over it. */
    opens?: { words: string[]; still?: string };
    /** It is the wide one of its lane, which `onWide` asks for. */
    open?: boolean;
    onWide?: () => void;
    /** Close to the remote: its wide picture is read, for the steps to come. */
    near?: boolean;
    focusKey?: string;
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
  }

  let { item, lang, opens, open = false, onWide, near = false, focusKey, onOpen, onFocusItem }: Props = $props();

  let q = $derived(queue.of.get(item.id));
  let progress = $derived(q && q.duration_secs > 0 ? q.position_secs / q.duration_secs : 0);
  let left = $derived(
    q && q.duration_secs > q.position_secs
      ? translate(lang, 'detail.remaining', { time: formatDuration(q.duration_secs - q.position_secs, lang) })
      : '',
  );

  const ARTICLES = new Set(['le', 'la', 'les', 'un', 'une', 'des', 'du', 'de', 'the', 'a', 'an']);
  // The first letters of the first two words that are not articles.
  let initials = $derived.by(() => {
    const words = item.name.trim().split(/\s+/).filter(Boolean);
    const significant = words.filter((w) => !ARTICLES.has(w.toLowerCase()));
    return (significant.length ? significant : words)
      .slice(0, 2)
      .map((w) => w[0])
      .join('')
      .toUpperCase();
  });

  // The episode's own picture first, the title's where it has none.
  let scene = $derived([
    ...(opens?.still ? [opens.still] : []),
    ...(['thumb', 'backdrop', 'poster'] as const).map((kind) => api.artworkUrl(kind, item.id)),
  ]);
  // it opens on a picture alone, never on the dark before it
  let ready = $state(false);

  // A card opens once the remote rests on it. Along a rail already open the wide place passes from card to card at
  // once: one opens as the other closes, and those after them only follow the rail. A held arrow passes over closed
  // cards. The remote back from another screen finds its card open.
  const REST = 180;
  const PASSING = 320;
  let resting = 0;

  async function focused(e: FocusEvent) {
    onFocusItem?.(item);
    const card = e.currentTarget as HTMLElement;
    if (!opens || !card.matches(':focus-visible')) return;
    const passing = performance.now() - moved < PASSING;
    moved = performance.now();
    const from = e.relatedTarget as Element | null;
    const rail = card.parentElement!;
    if (from) {
      if (!passing && from.matches('.open') && from.parentElement === rail) onWide?.();
      else resting = window.setTimeout(() => onWide?.(), REST);
      return;
    }
    rail.classList.add('found');
    onWide?.();
    await tick();
    // styled without its transitions before it has them again
    void card.offsetWidth;
    rail.classList.remove('found');
  }

  async function decoded(img: HTMLImageElement) {
    await img.decode().catch(() => {});
    ready = img.isConnected;
  }
</script>

<button
  type="button"
  class="card"
  class:opens
  class:open={open && ready}
  data-focusable="true"
  data-title={item.id}
  data-focus-key={focusKey}
  aria-label={[item.name, left].filter(Boolean).join(', ')}
  onclick={() => onOpen(item)}
  onfocus={focused}
  onblur={() => clearTimeout(resting)}
>
  <span class="leans">
    <span class="frame highlight">
      <!-- The placeholder is always under the picture: a slow or missing one never leaves a blank card. -->
      <span class="fallback" aria-hidden="true">
        <span class="monogram">{initials}</span>
        <span class="fallback-title">{item.name}</span>
      </span>
      <img use:picture={[api.artworkUrl('poster', item.id)]} alt="" loading="lazy" decoding="async" />
      {#if progress > 0}
        <span class="foot part">{@render bar('')}</span>
      {/if}
    </span>
    {#if opens && near}
      <!-- a door slides off the picture, which stands still behind it; the ring's own left end never moves -->
      <span class="scene">
        <span class="end"></span>
        <span class="door">
          <span class="view highlight">
            <img {@attach () => () => (ready = false)} use:picture={scene} alt="" onload={(e) => void decoded(e.currentTarget as HTMLImageElement)} />
            <span class="foot">
              <span class="words">{#each opens.words as line (line)}<span>{line}</span>{/each}</span>
              {#if progress > 0}{@render bar(left)}{/if}
            </span>
          </span>
        </span>
      </span>
    {/if}
  </span>
</button>

{#snippet bar(left: string)}
  <span class="bar">
    <span class="track"><span class="fill" style:width={`${Math.min(100, Math.max(4, progress * 100))}%`}></span></span>
    {#if left}<span class="left t-tabular">{left}</span>{/if}
  </span>
{/snippet}

<style>
  .card {
    --lift: var(--focus-lift);
    flex: none;
    display: block;
    width: var(--poster-w);
    outline: none;
    text-align: left;
  }

  .leans {
    display: block;
  }

  .frame {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 2 / 3;
    border-radius: var(--radius-poster);
    overflow: hidden;
    background: var(--bg-1);
    box-shadow: var(--shadow-rest);
  }

  .card:not(.opens):hover .leans {
    scale: 1.03;
  }

  /* what moves in the rail under the remote keeps a layer of its own: a move draws nothing */
  :global(.rail:focus-within) > .opens,
  .door,
  .view {
    will-change: transform, opacity;
  }

  /* a rail's card opens to the shape of a scene, those after it stepping aside */
  .opens {
    --lift: 1;
    position: relative;
    height: var(--poster-h);
    transition: transform var(--dur-open) var(--ease-calm), scale var(--dur-focus) ease-out;
  }

  :global(.rail.found *) {
    transition: none !important;
  }

  /* a lane takes its wide card's shape before the remote comes */
  @media not ((hover: hover) or (pointer: coarse)) {
    :global([data-lane] .rail:not(:focus-within) *) {
      transition: none !important;
    }
  }

  /* each card of the rail stacks by itself: the ring stays over the shadow of the next one, which lies over the glow
     until it steps aside */
  .open {
    z-index: 1;
  }

  .open ~ :global(*) {
    transform: translateX(calc(var(--open-w) - var(--poster-w)));
  }

  .open .frame {
    outline: none;
  }

  /* the ring is in it, so that one edge cuts both */
  .scene {
    --gap: 0.3125rem;
    --out: calc(var(--gap) + var(--focus-ring));
    --shut: calc(var(--open-w) - var(--poster-w));
    --round: calc(var(--radius-poster) + var(--out));
    position: absolute;
    inset: calc(0rem - var(--out));
    width: calc(var(--open-w) + 2 * var(--out));
    border-radius: var(--round);
    overflow: hidden;
  }

  .end,
  .door,
  .view {
    position: absolute;
    overflow: hidden;
  }

  .end,
  .door {
    inset: 0;
    border: var(--focus-ring) solid transparent;
    border-radius: var(--round);
  }

  .end {
    right: auto;
    width: calc(var(--poster-w) / 2);
    border-right: 0;
    border-radius: var(--round) 0 0 var(--round);
  }

  .door {
    border-left: 0;
    transform: translateX(calc(0rem - var(--shut)));
    transition: transform var(--dur-open) var(--ease-calm);
  }

  .view {
    inset: var(--gap) var(--gap) var(--gap) var(--out);
    border-radius: var(--radius-poster);
    background: var(--bg-1);
    opacity: 0;
    transform: translateX(var(--shut));
    /* shut before it gives way to the poster: no hole beside the card meanwhile */
    transition: transform var(--dur-open) var(--ease-calm), opacity 160ms 120ms ease-out;
  }

  .open:focus-visible :is(.end, .door) {
    border-color: var(--white);
  }

  .open .door {
    transform: none;
  }

  .open .view {
    opacity: 1;
    transform: none;
    transition-delay: 0ms;
  }

  img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .fallback {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--s16);
    padding: 0 var(--s16);
    text-align: center;
    color: var(--text-muted);
  }

  .monogram {
    font-size: var(--type-title);
    font-weight: 700;
    line-height: 1;
  }

  .fallback-title {
    font-size: var(--type-caption);
    line-height: 1.2;
    color: var(--text-secondary);
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .foot {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    padding: 1rem;
  }

  .foot.part {
    padding-top: 4rem;
    background: linear-gradient(0deg, rgb(0 0 0 / 0.6), transparent);
  }

  .scene .foot {
    /* over the picture's lit edge, which is then drawn with the picture alone */
    z-index: 1;
    padding: 5rem 1.625rem 1.5rem;
    background: linear-gradient(0deg, rgb(0 0 0 / 0.76), transparent);
    opacity: 0;
    transition: opacity var(--dur-focus) ease-out;
  }

  /* said once the door has room for it */
  .open .scene .foot {
    opacity: 1;
    transition-delay: 160ms;
  }

  .words {
    display: flex;
    flex-direction: column;
    font-size: 1.375rem;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .words > * {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .words > :first-child {
    font-size: 1.6875rem;
    font-weight: 600;
    letter-spacing: -0.018em;
    color: var(--white);
  }

  .bar {
    display: flex;
    align-items: center;
    gap: 1.125rem;
  }

  .words + .bar {
    margin-top: 0.75rem;
  }

  .left {
    font-size: 1.375rem;
    font-weight: 500;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .track {
    flex: 1;
    height: 0.375rem;
    border-radius: 0.1875rem;
    background: rgb(255 255 255 / 0.26);
    overflow: hidden;
  }

  .fill {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--white);
  }
</style>
