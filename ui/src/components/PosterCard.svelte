<script lang="ts">
  import { api } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang, TitleItem } from '../lib/types.ts';

  interface Props {
    item: TitleItem;
    lang: Lang;
    subtitle?: string;
    landscape?: boolean;
    progress?: number;
    /** What is left of a title part way through, said over its bar while focused. */
    left?: string;
    focusKey?: string;
    /** False in a grid, where the name is written on the placeholder instead. */
    caption?: boolean;
    /** The caption shown under the remote alone, the name written on the placeholder meanwhile. */
    reveal?: boolean;
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
  }

  let {
    item,
    lang,
    subtitle = '',
    landscape = false,
    progress = 0,
    left = '',
    focusKey,
    caption = true,
    reveal = false,
    onOpen,
    onFocusItem,
  }: Props = $props();

  let imgFailed = $state(false);

  let artUrl = $derived(api.artworkUrl(landscape ? 'thumb' : 'poster', item.id));
  let fallbackUrl = $derived(landscape ? api.artworkUrl('backdrop', item.id) : '');
  let usedFallback = $state(false);
  let activeSrc = $derived(usedFallback && fallbackUrl ? fallbackUrl : artUrl);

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

  function handleImgError() {
    if (landscape && !usedFallback && fallbackUrl) {
      usedFallback = true;
    } else {
      imgFailed = true;
    }
  }

  function handleFocus() {
    onFocusItem?.(item);
  }
</script>

<div class="card-wrap" class:landscape>
  <button
    type="button"
    class="card"
    class:landscape
    class:reveal
    data-focusable="true"
    data-focus-key={focusKey}
    onclick={() => onOpen(item)}
    onfocus={handleFocus}
    onmouseenter={handleFocus}
  >
    <div class="frame highlight" class:landscape>
      <!-- The placeholder is always under the picture: a slow or missing one never leaves a blank card. -->
      <div class="fallback" aria-hidden="true">
        <span class="monogram">{initials}</span>
        {#if !caption || reveal}<span class="fallback-title">{item.name}</span>{/if}
      </div>
      {#if !imgFailed}
        <img
          src={activeSrc}
          alt={item.name}
          loading="lazy"
          decoding="async"
          onerror={handleImgError}
        />
      {/if}

      {#if progress > 0}
        <div class="progress-veil">
          {#if left}<span class="left">{left}</span>{/if}
          <div class="progress-track">
            <div class="progress-fill" style:width={`${Math.min(100, progress * 100)}%`}></div>
          </div>
        </div>
      {/if}
    </div>

    {#if caption}
      <div class="caption">
        <div class="title" class:long={item.name.length > 26} style:--len={item.name.length}>{item.name}</div>
        <div class="meta t-tabular">
          {#if subtitle}
            {subtitle}
          {:else if item.kind === 'show'}
            {[translate(lang, 'common.series'), item.year].filter(Boolean).join(' · ')}
          {:else if item.year}
            {item.year}
          {/if}
        </div>
      </div>
    {/if}
  </button>
</div>

<style>
  .card-wrap {
    position: relative;
    flex: 0 0 auto;
    --card-w: var(--poster-w);
    width: var(--card-w);
  }

  .card-wrap.landscape {
    --card-w: var(--landscape-w);
  }

  .card {
    display: flex;
    flex-direction: column;
    width: 100%;
    text-align: center;
    outline: none;
  }

  /* No ring: the lift, the deeper shadow and the highlight (theme.css) are the focus, as on tvOS. */
  .frame {
    position: relative;
    width: 100%;
    aspect-ratio: 2 / 3;
    border-radius: var(--radius-poster);
    overflow: hidden;
    background: var(--bg-1);
    box-shadow: var(--shadow-rest);
    transition:
      transform var(--dur-focus) ease-out,
      box-shadow var(--dur-focus) ease-out;
  }

  .frame.landscape {
    aspect-ratio: 16 / 9;
    border-radius: var(--radius-card);
  }

  .card:hover .frame,
  .card:focus-visible .frame {
    transform: scale(1.1);
    box-shadow: var(--shadow-focus);
  }

  .frame img {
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
    font-weight: 800;
    letter-spacing: 1px;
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

  /* tvOS ResumeBar: a veil over the lower 42 %, the bar 20 in from the edges, what is left over it on focus */
  .progress-veil {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 42%;
    padding: 0 20px 20px;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    gap: var(--s16);
    background: linear-gradient(to top, rgba(11, 11, 15, 0.82), transparent);
  }

  .left {
    font-size: var(--type-caption-compact);
    font-weight: 600;
    color: var(--white);
    text-align: left;
    opacity: 0;
  }

  .card:hover .left,
  .card:focus-visible .left {
    opacity: 1;
  }

  .progress-track {
    height: 8px;
    border-radius: var(--radius-pill);
    background: rgba(244, 241, 250, 0.22);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    border-radius: var(--radius-pill);
    background: var(--accent);
  }

  /* Reserved whether shown or not: a focus moves nothing below it. */
  .caption {
    height: var(--poster-caption-h);
    padding-top: var(--s16);
    display: flex;
    flex-direction: column;
    gap: var(--s8);
    transition: transform var(--dur-focus) ease-out;
  }

  .card:hover .caption,
  .card:focus-visible .caption {
    transform: translateY(calc(var(--poster-h) * 0.05));
  }

  .reveal .caption {
    opacity: 0;
    transition:
      transform var(--dur-focus) ease-out,
      opacity var(--dur-focus) ease-out;
  }

  .reveal:is(:hover, :focus-visible) .caption {
    opacity: 1;
  }

  .reveal .title:not(.long) + .meta {
    font-size: var(--type-caption);
  }

  /* a name steps down to fit its one line, as tvOS fits it: about half an em a letter */
  .title {
    font-size: clamp(var(--type-caption-compact), var(--card-w) * 2 / var(--len), var(--type-caption));
    line-height: 1.2;
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .title.long {
    font-size: var(--type-caption-compact);
    white-space: normal;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }

  .meta {
    font-size: var(--type-caption-compact);
    line-height: 1.2;
    color: var(--text-muted);
    white-space: nowrap;
  }
</style>
