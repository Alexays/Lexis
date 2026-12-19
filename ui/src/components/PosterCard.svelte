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
    badge?: string;
    focusKey?: string;
    /** False in a grid, where the name is written on the placeholder instead. */
    caption?: boolean;
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
    onDismiss?: (item: TitleItem) => void;
  }

  let {
    item,
    lang,
    subtitle = '',
    landscape = false,
    progress = 0,
    badge = '',
    focusKey,
    caption = true,
    onOpen,
    onFocusItem,
    onDismiss,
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
    data-focusable="true"
    data-focus-key={focusKey}
    onclick={() => onOpen(item)}
    onfocus={handleFocus}
    onmouseenter={handleFocus}
  >
    <div class="frame" class:landscape>
      <!-- The placeholder is always under the picture: a slow or missing one never leaves a blank card. -->
      <div class="fallback" aria-hidden="true">
        <span class="monogram">{initials}</span>
        {#if !caption}<span class="fallback-title">{item.name}</span>{/if}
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

      {#if badge}
        <span class="corner-badge">{badge}</span>
      {/if}

      {#if progress > 0}
        <div class="progress-veil">
          <div class="progress-track">
            <div class="progress-fill" style:width={`${Math.max(4, Math.min(100, progress * 100))}%`}></div>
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

  {#if onDismiss}
    <button
      type="button"
      class="dismiss-btn"
      title={translate(lang, 'home.dismiss')}
      aria-label={translate(lang, 'home.dismiss')}
      onclick={(e) => {
        e.stopPropagation();
        onDismiss(item);
      }}
    >
      ×
    </button>
  {/if}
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

  /* No ring: the lift and the deeper shadow are the focus, as the system highlight is. */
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

  .corner-badge {
    position: absolute;
    top: 8px;
    right: 8px;
    padding: 3px 7px;
    border-radius: var(--radius-badge);
    background: rgba(11, 11, 15, 0.72);
    border: 1px solid rgba(244, 241, 250, 0.14);
    font-size: 10.5px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--white);
  }

  .progress-veil {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    padding: 18px 12px 10px;
    background: linear-gradient(to top, rgba(11, 11, 15, 0.82), transparent);
  }

  .progress-track {
    height: 5px;
    border-radius: var(--radius-pill);
    background: rgba(244, 241, 250, 0.22);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    border-radius: var(--radius-pill);
    background: var(--white);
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
    transform: translateY(15px);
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

  .dismiss-btn {
    position: absolute;
    top: 8px;
    left: 8px;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-size: 16px;
    line-height: 1;
    background: rgba(11, 11, 15, 0.78);
    border: 1px solid rgba(244, 241, 250, 0.16);
    color: var(--text-secondary);
    opacity: 0;
    transition:
      opacity var(--dur-focus) var(--ease-calm),
      background-color var(--dur-focus) var(--ease-calm),
      color var(--dur-focus) var(--ease-calm);
  }

  .card-wrap:hover .dismiss-btn,
  .card-wrap:focus-within .dismiss-btn {
    opacity: 1;
  }

  .dismiss-btn:hover,
  .dismiss-btn:focus-visible {
    outline: none;
    background: var(--white);
    color: var(--on-white);
  }
</style>
