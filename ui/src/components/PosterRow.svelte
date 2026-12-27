<script lang="ts">
  import { formatDuration, formatEpisodeCode } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { DetailResponse, Lang, QueueItem, SagaPlace, TitleItem } from '../lib/types.ts';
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
    /** Its place among the home's reasons, whose cards open under the remote. */
    lane?: number;
    /** The title under the remote, once read: its episode is named on the card. */
    shown?: DetailResponse | null;
    /** How the remote enters the rail from outside, as focus.ts reads a section's value: by geometry when unset. */
    entry?: 'head';
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
    onSeeAll?: () => void;
  }

  let { title, subtitle = '', items, places = [], resume, lang, focusPrefix = '', lane, shown = null, entry, onOpen, onFocusItem, onSeeAll }: Props =
    $props();

  // the one card a title just read renames: the others keep what they say, and nothing of them is worked out again
  let named = $derived.by(() => {
    const id = shown?.item.id;
    return id !== undefined && resume?.has(id) && items.some((i) => i.id === id) ? { id, title: shown?.up_next?.title } : null;
  });

  // The card the remote is on, once its rail is still: the cards within two of it hold their wide picture ready.
  const REST = 340;
  let on = $state(-9);
  let settling = 0;

  function reached(idx: number) {
    clearTimeout(settling);
    if (Math.abs(idx - on) > 1) on = idx;
    else settling = window.setTimeout(() => (on = idx), REST);
  }

  function opens(idx: number, item: TitleItem) {
    const place = places[idx];
    const q = resume?.get(item.id);
    return {
      line: place
        ? `${place.name}, ${place.position}/${place.size}`
        : (q && formatEpisodeCode(q.season, q.episode, lang)) || (item.year ? String(item.year) : ''),
      still: q && item.kind === 'show' ? q.resume_file_id : null,
    };
  }
</script>

<section class="row-band" data-lane={lane}>
  <header>
    <h2 class="t-row-title">{title}</h2>
    {#if subtitle}<p class="row-sub">{subtitle}</p>{/if}
  </header>

  <div class="rail" data-rail data-focus-section={entry ?? ''}>
    {#each items as item, idx (item.id)}
      {@const q = resume?.get(item.id)}
      <PosterCard
        {item}
        {lang}
        opens={lane === undefined ? undefined : opens(idx, item)}
        near={Math.abs(idx - on) < 3}
        episode={named?.id === item.id ? named.title : undefined}
        progress={q && q.duration_secs > 0 ? q.position_secs / q.duration_secs : 0}
        left={q && q.duration_secs > q.position_secs
          ? translate(lang, 'detail.remaining', { time: formatDuration(q.duration_secs - q.position_secs, lang) })
          : ''}
        focusKey={focusPrefix ? `${focusPrefix}:${item.id}` : undefined}
        {onOpen}
        onFocusItem={(it) => {
          reached(idx);
          onFocusItem?.(it);
        }}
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
    padding: 1.5rem var(--gutter);
    scroll-padding-inline: var(--gutter);
    scrollbar-width: none;
  }

  /* under the remote its last cards have the room to open too */
  :global(.remote) [data-lane] .rail {
    padding-right: calc(var(--gutter) + var(--open-w) - var(--poster-w));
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

  [data-lane] .see-all {
    transition-duration: var(--dur-open);
    transition-timing-function: var(--ease-calm);
  }

  @media (max-width: 600px) {
    .row-sub {
      display: none;
    }
  }
</style>
