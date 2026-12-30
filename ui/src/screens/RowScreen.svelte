<script lang="ts">
  import { api } from '../lib/api.ts';
  import { screenRead } from '../lib/focus.ts';
  import { translate } from '../lib/i18n.ts';
  import { say } from '../lib/rowWords.ts';
  import type { HomeReason, Lang, LaunchSurface, TitleItem } from '../lib/types.ts';
  import PosterCard from '../components/PosterCard.svelte';

  interface Props {
    lang: Lang;
    title: string;
    reason: HomeReason;
    /** The host's changes count a write or a scan answered: the row is read again past it. */
    changes?: number;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
  }

  let { lang, title, reason, changes = 0, onOpenTitle }: Props = $props();

  // what was read last, on the screen while it is read again
  let items = $state.raw<TitleItem[] | null>(null);
  let loading = $state(true);

  // the reason's one sentence, keyed by its type in camel case (why.recentlyAdded)
  let note = $derived.by(() => {
    const key = `why.${reason.type.replace(/_(\w)/g, (_, c: string) => c.toUpperCase())}`;
    const seed = 'seed' in reason ? reason.seed : '';
    return say(lang, key, { title: seed });
  });

  $effect(() => {
    void changes;
    let live = true;
    loading = true;
    void api
      .rowItems(reason)
      .then((res) => res.items, () => items ?? [])
      .then((read) => {
        if (!live) return;
        items = read;
        loading = false;
      });
    return () => {
      live = false;
    };
  });
</script>

<div class="row-screen" use:screenRead={loading}>
  <header class="head">
    <h1 class="t-display">{title}</h1>
    {#if items?.length}
      <span class="count t-tabular">
        {translate(lang, 'settings.titlesCount', { n: items.length.toLocaleString(lang) })}
      </span>
    {/if}
  </header>
  <p class="note">{note}</p>

  {#if !items}
    <p class="t-label late">{translate(lang, 'common.loading')}</p>
  {:else if items.length === 0}
    <div class="empty">
      <svg viewBox="0 0 30 46" aria-hidden="true"><path d="M3 4a3 3 0 0 1 3-3h18a3 3 0 0 1 3 3v40l-12-10-12 10z" /></svg>
      <h2 class="t-title">
        {translate(lang, reason.type === 'watchlist' ? 'row.emptyWatchlistTitle' : 'common.empty')}
      </h2>
      {#if reason.type === 'watchlist'}<p>{translate(lang, 'row.emptyWatchlist')}</p>{/if}
    </div>
  {:else}
    <div class="grid">
      {#each items as item (item.id)}
        <PosterCard
          {item}
          {lang}
          focusKey={`row:${item.id}`}
          onOpen={() => onOpenTitle(item.id, { surface: 'home_row', reason })}
        />
      {/each}
    </div>
  {/if}
</div>

<style>
  .row-screen {
    padding: var(--level-top) var(--gutter) calc(var(--s40) + var(--grid-run-out));
  }

  .head {
    display: flex;
    align-items: last baseline;
    gap: var(--s24);
  }

  .head h1 {
    margin: 0;
  }

  .count {
    font-size: var(--type-body);
    color: var(--text-muted);
    white-space: nowrap;
  }

  .note {
    max-width: var(--measure);
    margin: var(--s16) 0 var(--s40);
    font-size: var(--type-body);
    line-height: 1.4;
    color: var(--text-secondary);
    text-wrap: pretty;
  }

  .empty {
    min-height: 50vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--s16);
    text-align: center;
  }

  .empty svg {
    width: 1.875rem;
    height: 2.875rem;
    margin-bottom: var(--s8);
    fill: none;
    stroke: var(--text-muted);
    stroke-width: 2.4;
    stroke-linejoin: round;
  }

  .empty h2,
  .empty p {
    margin: 0;
  }

  .empty p {
    max-width: var(--measure);
    font-size: var(--type-body);
    line-height: 1.4;
    color: var(--text-secondary);
    text-wrap: balance;
  }

  .grid {
    --poster-w: 100%;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(max(11.75rem, 140px), 1fr));
    gap: var(--s40) var(--s24);
  }

  @media (max-width: 900px) {
    .grid {
      grid-template-columns: repeat(auto-fill, minmax(12rem, 1fr));
      gap: var(--s24);
    }
  }

  @media (max-width: 600px) {
    .row-screen {
      padding-top: 7.5rem;
      padding-bottom: 10rem;
    }

    .grid {
      grid-template-columns: repeat(auto-fill, minmax(9.5rem, 1fr));
      gap: 1rem;
    }
  }
</style>
