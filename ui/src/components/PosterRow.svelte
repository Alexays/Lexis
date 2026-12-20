<script lang="ts">
  import { formatDuration, formatEpisodeCode } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang, QueueItem, SagaPlace, TitleItem } from '../lib/types.ts';
  import PosterCard from './PosterCard.svelte';

  interface Props {
    title: string;
    subtitle?: string;
    items: TitleItem[];
    places?: SagaPlace[];
    /** The titles part way through, by id: each carries its bar wherever it is shown. */
    resume?: Map<number, QueueItem>;
    lang: Lang;
    focusPrefix?: string;
    /** Its place among the home's reasons, which the hero's room follows. */
    lane?: number;
    /** How the remote enters the rail from outside, as focus.ts reads a section's value: by geometry when unset. */
    entry?: 'head';
    /** The library's poster, as tvOS's Rail: its name on the placeholder, its caption shown under the remote alone. */
    poster?: boolean;
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
    onSeeAll?: () => void;
  }

  let {
    title,
    subtitle = '',
    items,
    places = [],
    resume,
    lang,
    focusPrefix = '',
    lane,
    entry,
    poster = false,
    onOpen,
    onFocusItem,
    onSeeAll,
  }: Props = $props();

  function subtitleFor(idx: number, item: TitleItem): string {
    const place = places[idx];
    if (place) {
      return `${place.name} · ${place.position}/${place.size}`;
    }
    const q = resume?.get(item.id);
    return (q && formatEpisodeCode(q.season, q.episode, lang)) || (item.year ? String(item.year) : '');
  }
</script>

<section class="row-band" class:poster data-lane={lane}>
  <div class="row-header">
    <div class="row-headings">
      <h2 class="t-row-title">{title}</h2>
      {#if subtitle}
        <p class="row-sub">{subtitle}</p>
      {/if}
    </div>
  </div>

  <div class="rail" data-focus-section={entry ?? ''}>
    {#each items as item, idx (item.id)}
      {@const q = resume?.get(item.id)}
      <PosterCard
        {item}
        {lang}
        subtitle={subtitleFor(idx, item)}
        progress={q && q.duration_secs > 0 ? q.position_secs / q.duration_secs : 0}
        left={q && q.duration_secs > q.position_secs
          ? translate(lang, 'detail.remaining', { time: formatDuration(q.duration_secs - q.position_secs, lang) })
          : ''}
        focusKey={focusPrefix ? `${focusPrefix}:${item.id}` : undefined}
        reveal={poster}
        {onOpen}
        {onFocusItem}
      />
    {/each}
    {#if onSeeAll}
      <button
        type="button"
        class="see-all"
        data-focus-key={focusPrefix ? `${focusPrefix}:more` : undefined}
        onclick={onSeeAll}
      >
        <span class="see-all-face">{translate(lang, 'row.more')}</span>
      </button>
    {/if}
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
    max-width: 100%;
    white-space: pre;
    overflow: hidden;
    text-overflow: ellipsis;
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

  .poster {
    --poster-w: var(--rail-poster-w);
    --poster-h: var(--rail-poster-h);
  }

  .poster .rail {
    padding-block: var(--focus-inset);
  }

  .rail::-webkit-scrollbar {
    display: none;
  }

  /* a poster's frame, with the caption band the cards hang their names in kept below it */
  .see-all {
    flex: 0 0 auto;
    width: var(--poster-w);
    padding-bottom: var(--poster-caption-h);
    outline: none;
  }

  .see-all-face {
    display: flex;
    align-items: center;
    justify-content: center;
    height: var(--poster-h);
    padding: 0 var(--s16);
    border-radius: var(--radius-poster);
    background: var(--glass-control);
    box-shadow: var(--shadow-rest);
    font-size: var(--type-caption);
    color: var(--text);
    transition:
      transform var(--dur-focus) ease-out,
      box-shadow var(--dur-focus) ease-out;
  }

  .see-all:hover .see-all-face,
  .see-all:focus-visible .see-all-face {
    transform: scale(1.1);
    background: var(--white);
    color: var(--on-white);
    box-shadow: var(--shadow-focus);
  }
</style>
