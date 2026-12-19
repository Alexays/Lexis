<script lang="ts">
  import { api } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import type { HomeReason, Lang, LaunchSurface, TitleItem } from '../lib/types.ts';
  import PosterCard from '../components/PosterCard.svelte';

  interface Props {
    lang: Lang;
    title: string;
    subtitle?: string;
    reason: HomeReason;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
  }

  let { lang, title, subtitle, reason, onOpenTitle }: Props = $props();

  let items = $state<TitleItem[]>([]);
  let loading = $state(true);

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
      .finally(() => {
        loading = false;
      });
  });
</script>

<div class="row-screen">
  <header class="head">
    <h1 class="t-title">{title}</h1>
    {#if subtitle}
      <p class="sub">{subtitle}</p>
    {/if}
  </header>

  {#if loading}
    <p class="t-label">{translate(lang, 'common.loading')}</p>
  {:else if items.length === 0}
    <p class="sub">{translate(lang, 'common.empty')}</p>
  {:else}
    <div class="grid">
      {#each items as item (item.id)}
        <PosterCard
          {item}
          {lang}
          onOpen={() => onOpenTitle(item.id, { surface: 'home_row', reason })}
        />
      {/each}
    </div>
  {/if}
</div>

<style>
  .row-screen {
    padding: calc(var(--nav-height) + var(--s24)) var(--gutter) var(--s64);
    display: flex;
    flex-direction: column;
    gap: var(--s24);
  }

  .head h1 {
    margin: 0;
  }

  .sub {
    margin: 6px 0 0;
    color: var(--text-secondary);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--poster-w), 1fr));
    gap: var(--s24) var(--s16);
    justify-items: start;
  }
</style>
