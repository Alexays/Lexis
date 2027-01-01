<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Lang, TitleItem } from '../lib/types.ts';
  import PosterCard from './PosterCard.svelte';

  interface Props {
    title: string;
    subtitle?: string;
    items: TitleItem[];
    lang: Lang;
    focusPrefix?: string;
    /** Its place among the home's reasons. */
    lane?: number;
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
    onSeeAll?: () => void;
  }

  let { title, subtitle = '', items, lang, focusPrefix = '', lane, onOpen, onFocusItem, onSeeAll }: Props = $props();

</script>

<section class="row-band" data-lane={lane}>
  <header>
    <h2 class="t-row-title">{title}</h2>
    {#if subtitle}<p class="row-sub">{subtitle}</p>{/if}
  </header>

  <div class="rail" data-rail data-focus-section>
    {#each items as item (item.id)}
      <PosterCard
        {item}
        {lang}
        focusKey={focusPrefix ? `${focusPrefix}:${item.id}` : undefined}
        {onOpen}
        {onFocusItem}
      />
    {/each}
    {#if onSeeAll}
      <button type="button" class="see-all lit" data-focus-key={focusPrefix ? `${focusPrefix}:more` : undefined} onclick={onSeeAll}>
        {translate(lang, 'row.more')}
      </button>
    {/if}
  </div>
</section>

<style>
  header {
    display: flex;
    align-items: baseline;
    gap: var(--s16);
    height: 2.25rem;
    padding: 0 var(--gutter);
  }

  h2 {
    margin: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .row-sub {
    margin: 0;
    font-size: var(--type-caption);
    color: var(--text-muted);
    white-space: nowrap;
  }

  .rail {
    display: flex;
    gap: 1.375rem;
    overflow-x: auto;
    /* it cuts what leaves it: room for a card grown, ringed and leaning */
    margin-block: -0.75rem;
    padding: 2.25rem var(--gutter);
    scroll-padding-inline: var(--gutter);
    scrollbar-width: none;
  }

  .see-all {
    flex: none;
    width: var(--poster-w);
    height: var(--poster-h);
    padding: 0 var(--s16);
    border-radius: var(--radius-poster);
    background: var(--glass-control);
    font-size: var(--type-caption);
    font-weight: 600;
  }

  @media (max-width: 600px) {
    .row-sub {
      display: none;
    }
  }
</style>
