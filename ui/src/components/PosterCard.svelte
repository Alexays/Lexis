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
    onOpen,
    onFocusItem,
    onDismiss,
  }: Props = $props();

  let imgFailed = $state(false);

  let artUrl = $derived(api.artworkUrl(landscape ? 'thumb' : 'poster', item.id));
  let fallbackUrl = $derived(landscape ? api.artworkUrl('backdrop', item.id) : '');
  let usedFallback = $state(false);
  let activeSrc = $derived(usedFallback && fallbackUrl ? fallbackUrl : artUrl);

  let initials = $derived.by(() => {
    const words = item.name.trim().split(/\s+/).filter(Boolean);
    if (words.length === 0) return 'L';
    if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
    return (words[0][0] + words[1][0]).toUpperCase();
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
      {#if !imgFailed}
        <img
          src={activeSrc}
          alt={item.name}
          loading="lazy"
          decoding="async"
          onerror={handleImgError}
        />
      {:else}
        <div class="fallback" aria-hidden="true">
          <span class="monogram">{initials}</span>
          <span class="fallback-title">{item.name}</span>
        </div>
      {/if}

      {#if badge}
        <span class="corner-badge">{badge}</span>
      {:else if item.kind === 'show' && !landscape}
        <span class="corner-badge">{translate(lang, 'common.series')}</span>
      {/if}

      {#if progress > 0}
        <div class="progress-veil">
          <div class="progress-track">
            <div class="progress-fill" style:width={`${Math.max(4, Math.min(100, progress * 100))}%`}></div>
          </div>
        </div>
      {/if}
    </div>

    <div class="caption">
      <div class="title">{item.name}</div>
      <div class="meta t-tabular">
        {#if subtitle}
          {subtitle}
        {:else if item.year}
          {item.year}
        {/if}
      </div>
    </div>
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
    width: var(--poster-w);
  }

  .card-wrap.landscape {
    width: var(--landscape-w);
  }

  .card {
    display: flex;
    flex-direction: column;
    width: 100%;
    text-align: left;
    outline: none;
  }

  .frame {
    position: relative;
    width: 100%;
    aspect-ratio: 2 / 3;
    border-radius: var(--radius-poster);
    overflow: hidden;
    background: linear-gradient(155deg, var(--bg-2) 0%, #1d1b28 100%);
    border: 1px solid rgba(244, 241, 250, 0.08);
    box-shadow: var(--shadow-rest);
    transform: translateZ(0) scale(1);
    transition:
      transform var(--dur-focus) var(--ease-calm),
      box-shadow var(--dur-focus) var(--ease-calm),
      border-color var(--dur-focus) var(--ease-calm);
    will-change: transform;
  }

  .frame.landscape {
    aspect-ratio: 16 / 9;
    border-radius: var(--radius-card);
  }

  .card:hover .frame,
  .card:focus-visible .frame {
    transform: translateZ(0) scale(var(--focus-lift));
    border-color: var(--white);
    box-shadow:
      0 0 0 var(--focus-ring) var(--white),
      var(--shadow-focus);
  }

  .frame img {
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
    padding: var(--s16);
    text-align: center;
    background:
      radial-gradient(circle at 30% 20%, rgba(182, 156, 255, 0.16), transparent 60%),
      linear-gradient(160deg, #191922 0%, #101016 100%);
  }

  .monogram {
    font-family: var(--font-display);
    font-size: 38px;
    font-weight: 800;
    letter-spacing: -0.04em;
    color: rgba(244, 241, 250, 0.28);
  }

  .fallback-title {
    margin-top: var(--s8);
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text-secondary);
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

  /* Reserved caption slot prevents any vertical jump on focus */
  .caption {
    height: var(--poster-caption-h);
    padding-top: 12px;
    overflow: hidden;
    transition: transform var(--dur-focus) var(--ease-calm);
  }

  .card:hover .caption,
  .card:focus-visible .caption {
    transform: translateY(4px);
  }

  .title {
    font-size: 13.5px;
    font-weight: 600;
    line-height: 1.25;
    color: var(--text);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .card:hover .title,
  .card:focus-visible .title {
    color: var(--white);
  }

  .meta {
    margin-top: 2px;
    font-size: 12px;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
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
