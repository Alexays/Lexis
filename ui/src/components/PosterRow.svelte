<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Lang, SagaPlace, TitleItem } from '../lib/types.ts';
  import PosterCard from './PosterCard.svelte';

  interface Props {
    title: string;
    subtitle?: string;
    items: TitleItem[];
    places?: SagaPlace[];
    lang: Lang;
    more?: boolean;
    focusPrefix?: string;
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
    onSeeAll?: () => void;
  }

  let {
    title,
    subtitle = '',
    items,
    places = [],
    lang,
    more = false,
    focusPrefix = '',
    onOpen,
    onFocusItem,
    onSeeAll,
  }: Props = $props();

  function subtitleFor(idx: number, item: TitleItem): string {
    const place = places[idx];
    if (place) {
      return `${place.name} · ${place.position}/${place.size}`;
    }
    return item.year ? String(item.year) : '';
  }
</script>

<section class="row-band">
  <div class="row-header">
    <div class="row-headings">
      <h2 class="t-row-title">{title}</h2>
      {#if subtitle}
        <p class="row-sub">{subtitle}</p>
      {/if}
    </div>
    {#if more && onSeeAll}
      <button type="button" class="chip" onclick={onSeeAll}>
        {translate(lang, 'row.more')}
      </button>
    {/if}
  </div>

  <div class="rail">
    {#each items as item, idx (item.id)}
      <PosterCard
        {item}
        {lang}
        subtitle={subtitleFor(idx, item)}
        focusKey={focusPrefix ? `${focusPrefix}:${item.id}` : undefined}
        {onOpen}
        {onFocusItem}
      />
    {/each}
  </div>
</section>

<style>
  .row-band {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .row-header {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--s16);
    padding: 0 var(--gutter);
  }

  .row-headings {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: var(--s16);
  }

  .row-headings h2 {
    margin: 0;
  }

  .row-sub {
    margin: 0;
    font-size: var(--type-caption);
    color: var(--text-muted);
  }

  .rail {
    display: flex;
    gap: var(--s24);
    overflow-x: auto;
    overflow-y: visible;
    padding: 15px var(--gutter);
    scroll-padding-inline: var(--gutter);
    scrollbar-width: none;
  }

  .rail::-webkit-scrollbar {
    display: none;
  }
</style>
