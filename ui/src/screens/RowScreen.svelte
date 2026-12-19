<script lang="ts">
  import { tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { restoreFocus } from '../lib/focus.ts';
  import { translate } from '../lib/i18n.ts';
  import type { HomeReason, Lang, LaunchSurface, TitleItem } from '../lib/types.ts';
  import PosterCard from '../components/PosterCard.svelte';

  interface Props {
    lang: Lang;
    title: string;
    reason: HomeReason;
    /** The My List tab: under the bar, and the remote stays on its pill. */
    tab?: boolean;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
  }

  let { lang, title, reason, tab = false, onOpenTitle }: Props = $props();

  let items = $state<TitleItem[]>([]);
  let loading = $state(true);
  let grid = $state<HTMLElement>();

  // the reason's one sentence, keyed by its type in camel case (why.recentlyAdded)
  let note = $derived.by(() => {
    const key = `why.${reason.type.replace(/_(\w)/g, (_, c: string) => c.toUpperCase())}`;
    const seed = 'seed' in reason ? reason.seed : '';
    return translate(lang, key, { title: seed });
  });

  $effect(() => {
    const r = reason;
    loading = true;
    void api
      .rowItems(r)
      .then((res) => {
        items = res.items;
      })
      .catch(() => {
        items = [];
      })
      .finally(async () => {
        loading = false;
        await tick();
        restoreFocus(`row:${title}`);
        // a row opened lands the remote on its head, as the tvOS one does
        if (!tab && !grid?.contains(document.activeElement)) grid?.querySelector<HTMLElement>('button')?.focus();
      });
  });
</script>

<div class="row-screen" class:tab>
  <header class="head">
    <h1 class="t-display">{title}</h1>
    {#if !loading && items.length > 0}
      <span class="count t-tabular">
        {translate(lang, 'settings.titlesCount', { n: items.length.toLocaleString(lang) })}
      </span>
    {/if}
  </header>
  <p class="note">{note}</p>

  {#if loading}
    <p class="t-label">{translate(lang, 'common.loading')}</p>
  {:else if items.length === 0}
    <p class="note">{translate(lang, 'common.empty')}</p>
  {:else}
    <div class="grid" bind:this={grid}>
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
    padding: var(--s64) var(--gutter) 82px;
  }

  .tab {
    padding-top: calc(var(--nav-height) + 33px);
  }

  /* the taller line box SwiftUI gives the display face */
  .head {
    padding: 10px 0 11px;
    display: flex;
    align-items: last baseline;
    justify-content: space-between;
    gap: var(--s24);
  }

  .head h1 {
    margin: 0;
  }

  .count {
    font-size: var(--type-body);
    color: var(--text-secondary);
  }

  .note {
    max-width: 1180px;
    margin: var(--s16) 0 0;
    font-size: var(--type-body);
    color: var(--text-secondary);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(8, var(--poster-w));
    gap: var(--s40) var(--s24);
    padding-top: var(--s40);
  }
</style>
