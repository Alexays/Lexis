<script lang="ts">
  import { api } from '../lib/api.ts';
  import type { Lang, TitleItem } from '../lib/types.ts';

  interface Props {
    item: TitleItem;
    lang: Lang;
    /** Opens into a wide picture under the remote, which says this under its name, or its episode's, over its foot. */
    opens?: { line: string; still?: number | null };
    episode?: string | null;
    progress?: number;
    /** What is left of a title part way through. */
    left?: string;
    focusKey?: string;
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
  }

  let { item, opens, episode, progress = 0, left = '', focusKey, onOpen, onFocusItem }: Props = $props();

  let failed = $state(false);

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

  // The wide picture is asked for once the remote rests here, the episode's own first.
  const REST = 180;
  let wide = $state<string[]>([]);
  let resting = 0;
  let open = $state(false);

  function focused(e: FocusEvent) {
    onFocusItem?.(item);
    if (!opens || !(e.currentTarget as HTMLElement).matches(':focus-visible')) return;
    open = true;
    const still = opens.still;
    resting = window.setTimeout(() => {
      wide = [...(still ? [api.artworkUrl('still', still)] : []), api.artworkUrl('thumb', item.id), api.artworkUrl('backdrop', item.id)];
    }, REST);
  }

  function blurred() {
    clearTimeout(resting);
    open = false;
    wide = [];
  }
</script>

<button
  type="button"
  class="card"
  class:opens
  class:open
  data-focusable="true"
  data-focus-key={focusKey}
  aria-label={[item.name, left].filter(Boolean).join(', ')}
  onclick={() => onOpen(item)}
  onfocus={focused}
  onblur={blurred}
>
  <span class="frame highlight">
    <!-- The placeholder is always under the picture: a slow or missing one never leaves a blank card. -->
    <span class="fallback" aria-hidden="true">
      <span class="monogram">{initials}</span>
      <span class="fallback-title">{item.name}</span>
    </span>
    {#if !failed}
      <img src={api.artworkUrl('poster', item.id)} alt="" loading="lazy" decoding="async" onerror={() => (failed = true)} />
    {/if}
    {#if progress > 0 && !open}
      <span class="foot part">{@render bar()}</span>
    {/if}
  </span>
  {#if open && opens}
    <!-- over the poster and the room its neighbours leave it: the rail itself never moves -->
    <span class="scene highlight">
      {#if wide.length > 0}
        {#key wide[0]}
          <img
            class="wide"
            src={wide[0]}
            alt=""
            onload={(e) => (e.currentTarget as HTMLElement).classList.add('in')}
            onerror={() => (wide = wide.slice(1))}
          />
        {/key}
      {/if}
      <span class="foot">
        <span class="words"><strong>{episode || item.name}</strong>{#if opens.line}<span>{opens.line}</span>{/if}</span>
        {#if progress > 0}{@render bar()}{/if}
      </span>
    </span>
  {/if}
</button>

{#snippet bar()}
  <span class="bar">
    <span class="track"><span class="fill" style:width={`${Math.min(100, Math.max(4, progress * 100))}%`}></span></span>
    {#if open && left}<span class="left t-tabular">{left}</span>{/if}
  </span>
{/snippet}

<style>
  .card {
    flex: none;
    display: block;
    width: var(--poster-w);
    outline: none;
    text-align: left;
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
    transition: transform var(--dur-focus) ease-out;
  }

  .card:not(.open):focus-visible .frame {
    transform: scale(var(--focus-lift));
  }

  .card:not(.open):hover .frame {
    transform: scale(1.03);
  }

  /* a rail's card opens to the shape of a scene, those after it stepping aside */
  .opens {
    position: relative;
    height: var(--poster-h);
    transition: transform var(--dur-open) var(--ease-calm);
  }

  .open ~ :global(*) {
    transform: translateX(calc(var(--open-w) - var(--poster-w)));
  }

  .open > .frame {
    outline: none;
    box-shadow: none;
  }

  .scene {
    position: absolute;
    top: 0;
    left: 0;
    width: var(--open-w);
    height: 100%;
    border-radius: var(--radius-poster);
    overflow: hidden;
    background: linear-gradient(90deg, transparent var(--poster-w), var(--bg-1) 0);
    animation: appear 200ms ease-out;
  }

  @keyframes appear {
    from {
      opacity: 0;
    }
  }

  img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .wide {
    opacity: 0;
    transition: opacity var(--dur-overlay-out) ease-out;
  }

  .wide:global(.in) {
    opacity: 1;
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
    font-size: var(--type-caption-compact);
    line-height: 1.2;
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
    padding: 5rem 1.625rem 1.5rem;
    background: linear-gradient(0deg, rgb(0 0 0 / 0.76), transparent);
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

  .words strong {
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
