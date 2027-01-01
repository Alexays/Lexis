<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatDuration } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import { picture } from '../lib/picture.ts';
  import { queue } from '../lib/queue.svelte.ts';
  import type { Lang, TitleItem } from '../lib/types.ts';

  interface Props {
    item: TitleItem;
    lang: Lang;
    focusKey?: string;
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
  }

  let { item, lang, focusKey, onOpen, onFocusItem }: Props = $props();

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
</script>

<button
  type="button"
  class="card"
  data-focusable="true"
  data-title={item.id}
  data-focus-key={focusKey}
  aria-label={[item.name, left].filter(Boolean).join(', ')}
  onclick={() => onOpen(item)}
  onfocus={() => onFocusItem?.(item)}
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
        <span class="foot">
          <span class="track"><span class="fill" style:width={`${Math.min(100, Math.max(4, progress * 100))}%`}></span></span>
        </span>
      {/if}
    </span>
  </span>
</button>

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

  .card:hover .leans {
    scale: 1.03;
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
    padding: 4rem 1rem 1rem;
    background: linear-gradient(0deg, rgb(0 0 0 / 0.6), transparent);
  }

  .track {
    display: block;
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
