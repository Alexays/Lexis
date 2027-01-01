<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatEpisodeCode } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import { queue } from '../lib/queue.svelte.ts';
  import { spoilers } from '../lib/spoilers.svelte.ts';
  import type { Lang, SagaPlace, TitleItem } from '../lib/types.ts';
  import PosterCard from './PosterCard.svelte';

  interface Props {
    title: string;
    subtitle?: string;
    items: TitleItem[];
    places?: SagaPlace[];
    lang: Lang;
    focusPrefix?: string;
    /** Its place among the home's reasons, whose cards open under the remote. */
    lane?: number;
    onOpen: (item: TitleItem) => void;
    onFocusItem?: (item: TitleItem) => void;
    onSeeAll?: () => void;
  }

  let { title, subtitle = '', items, places = [], lang, focusPrefix = '', lane, onOpen, onFocusItem, onSeeAll }: Props = $props();

  // The card the remote is on, once its rail is still: the cards within two of it hold their wide picture ready.
  const REST = 340;
  let on = $state(-9);
  let settling = 0;

  function reached(idx: number) {
    clearTimeout(settling);
    if (Math.abs(idx - on) > 1) on = idx;
    else settling = window.setTimeout(() => (on = idx), REST);
  }

  // One card of a lane is wide: the one the remote was on last, its head before that (no title is -1). The remote, which
  // sees about one lane at a time, so comes to a card already open. Under a pointer none is.
  const remote = !matchMedia('(hover: hover) or (pointer: coarse)').matches;
  let last = -1;
  let wide = $state<number | null>(remote ? last : null);
  let open = $derived(wide === null || items.some((item) => item.id === wide) ? wide : items[0]?.id);

  function left(e: FocusEvent) {
    const to = e.relatedTarget as Element | null;
    if ((e.currentTarget as Element).contains(to)) wide = null;
    else if (remote) wide ??= last;
    // a card stays open under its own menu
    else if (!to?.closest('dialog')) wide = null;
  }

  function opens(idx: number, item: TitleItem) {
    const place = places[idx];
    const q = queue.of.get(item.id);
    const masked = spoilers.hide && !q?.watched;
    // an episode not to be told of leaves its place to the one seen last, unless the viewer is part way through it
    const pictured = masked && !q?.position_secs ? q?.seen_file_id : q?.resume_file_id;
    return {
      words: [
        masked ? '' : q?.episode_name,
        place ? `${place.name}, ${place.position}/${place.size}` : q && formatEpisodeCode(q.season, q.episode, lang),
      ].filter((line) => !!line) as string[],
      still: pictured && item.kind === 'show' ? api.artworkUrl('still', pictured) : undefined,
    };
  }
</script>

<section class="row-band" data-lane={lane}>
  <header>
    <h2 class="t-row-title">{title}</h2>
    {#if subtitle}<p class="row-sub">{subtitle}</p>{/if}
  </header>

  <div class="rail" data-rail data-focus-section={lane === undefined ? '' : 'open'} onfocusout={left}>
    {#each items as item, idx (item.id)}
      <PosterCard
        {item}
        {lang}
        opens={lane === undefined ? undefined : opens(idx, item)}
        open={lane !== undefined && item.id === open}
        near={item.id === open || Math.abs(idx - on) < 3}
        focusKey={focusPrefix ? `${focusPrefix}:${item.id}` : undefined}
        {onOpen}
        onWide={() => (wide = item.id)}
        onFocusItem={(it) => {
          last = item.id;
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
    /* it cuts what leaves it: room for a card grown, ringed and leaning */
    margin-block: -0.75rem;
    padding: 2.25rem var(--gutter);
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
