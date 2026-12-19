<script module lang="ts">
  import type { LibrarySort } from '../lib/types.ts';

  const savedLibraryView: {
    sort: LibrarySort;
    genre: string | null;
    unwatched: boolean;
    uhd: boolean;
  } = {
    sort: 'name',
    genre: null,
    unwatched: false,
    uhd: false,
  };
</script>

<script lang="ts">
  import { tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { restoreFocus } from '../lib/focus.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    Lang,
    LaunchSurface,
    LibraryFacets,
    LibraryLetter,
    TitleItem,
  } from '../lib/types.ts';
  import PosterCard from '../components/PosterCard.svelte';

  interface Props {
    lang: Lang;
    kind: 'movie' | 'show';
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
  }

  let { lang, kind, onOpenTitle }: Props = $props();

  let sort = $state<LibrarySort>(savedLibraryView.sort);
  let genre = $state<string | null>(savedLibraryView.genre);
  let unwatched = $state(savedLibraryView.unwatched);
  let uhd = $state(savedLibraryView.uhd);
  let offset = $state(0);

  let items = $state<TitleItem[]>([]);
  let total = $state(0);
  let letters = $state<LibraryLetter[]>([]);
  let facets = $state<LibraryFacets | null>(null);
  let loading = $state(true);

  const PAGE_SIZE = 60;

  async function fetchLibrary(resetOffset: boolean) {
    loading = true;
    const nextOffset = resetOffset ? 0 : offset;
    if (resetOffset) offset = 0;

    try {
      const res = await api.library({
        kind,
        sort,
        genre,
        unwatched,
        uhd,
        offset: nextOffset,
        limit: PAGE_SIZE,
      });
      items = resetOffset ? res.items : [...items, ...res.items];
      total = res.total;
      letters = res.letters;
      facets = res.facets;
    } catch {
      if (resetOffset) {
        items = [];
        total = 0;
      }
    } finally {
      loading = false;
      await tick();
      restoreFocus('library');
    }
  }

  async function loadAtOffset(targetOffset: number) {
    loading = true;
    offset = targetOffset;
    try {
      const res = await api.library({
        kind,
        sort,
        genre,
        unwatched,
        uhd,
        offset: targetOffset,
        limit: PAGE_SIZE,
      });
      items = res.items;
      total = res.total;
      letters = res.letters;
      facets = res.facets;
    } finally {
      loading = false;
      await tick();
      restoreFocus('library');
    }
  }

  function loadMore() {
    offset += PAGE_SIZE;
    void fetchLibrary(false);
  }

  $effect(() => {
    savedLibraryView.sort = sort;
    savedLibraryView.genre = genre;
    savedLibraryView.unwatched = unwatched;
    savedLibraryView.uhd = uhd;
    void fetchLibrary(true);
  });
</script>

<div class="library-screen">
  <header class="lib-head">
    <h1 class="t-display">{translate(lang, kind === 'movie' ? 'nav.movies' : 'nav.series')}</h1>
    <span class="count t-tabular">{translate(lang, 'library.count', { n: total })}</span>
  </header>

  <div class="filter-bar glass-panel">
    <div class="filter-group">
      {#each (['name', 'year', 'recently_added'] as const) as s (s)}
        <button
          type="button"
          class="chip"
          class:active={sort === s}
          onclick={() => (sort = s)}
        >
          {translate(lang, `library.sort.${s}`)}
        </button>
      {/each}
    </div>

    <div class="filter-group">
      <button
        type="button"
        class="chip"
        class:active={unwatched}
        onclick={() => (unwatched = !unwatched)}
      >
        {translate(lang, 'library.unwatched')}
      </button>
      <button
        type="button"
        class="chip"
        class:active={uhd}
        onclick={() => (uhd = !uhd)}
      >
        {translate(lang, 'library.uhd')}
      </button>
    </div>

    {#if facets && facets.genres.length > 0}
      <div class="genre-rail">
        <button
          type="button"
          class="chip"
          class:active={genre === null}
          onclick={() => (genre = null)}
        >
          {translate(lang, 'library.allGenres')}
        </button>
        {#each facets.genres.slice(0, 14) as g (g)}
          <button
            type="button"
            class="chip"
            class:active={genre === g}
            onclick={() => (genre = genre === g ? null : g)}
          >
            {g}
          </button>
        {/each}
      </div>
    {/if}
  </div>

  {#if sort === 'name' && letters.length > 1}
    <div class="letters-bar">
      {#each letters as l (l.letter)}
        <button
          type="button"
          class="letter-btn"
          onclick={() => loadAtOffset(l.offset)}
        >
          {l.letter}
        </button>
      {/each}
    </div>
  {/if}

  {#if loading && items.length === 0}
    <p class="t-label">{translate(lang, 'common.loading')}</p>
  {:else if items.length === 0}
    <div class="empty-box glass-panel">
      <h2 class="t-headline">
        {translate(lang, genre || unwatched || uhd ? 'library.filterEmpty' : 'library.emptyTitle')}
      </h2>
      {#if !genre && !unwatched && !uhd}
        <p>{translate(lang, 'library.emptyBody')}</p>
      {/if}
    </div>
  {:else}
    <div class="grid">
      {#each items as item (`${item.kind}-${item.id}`)}
        <PosterCard
          {item}
          {lang}
          focusKey={`library:${item.kind}-${item.id}`}
          caption={false}
          onOpen={() => onOpenTitle(item.id, { surface: 'library' })}
        />
      {/each}
    </div>

    {#if items.length < total}
      <div class="load-more">
        <button type="button" class="btn" disabled={loading} onclick={loadMore}>
          {translate(lang, 'library.loadMore')}
        </button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .library-screen {
    padding: calc(var(--nav-height) + var(--s24)) var(--gutter) var(--s64);
    display: flex;
    flex-direction: column;
    gap: var(--s24);
  }

  .lib-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: var(--s16);
  }

  .lib-head h1 {
    margin: 0;
  }

  .count {
    font-size: var(--type-body);
    color: var(--text-secondary);
  }

  .filter-bar {
    padding: 14px 18px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .filter-group {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .genre-rail {
    display: flex;
    gap: 8px;
    overflow-x: auto;
    padding-bottom: 2px;
    scrollbar-width: none;
  }

  .genre-rail::-webkit-scrollbar {
    display: none;
  }

  .letters-bar {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .letter-btn {
    min-width: 28px;
    height: 28px;
    border-radius: var(--radius-badge);
    font-size: 12px;
    font-weight: 600;
    color: var(--text-muted);
    background: var(--glass-panel);
    border: 1px solid transparent;
    transition:
      background-color var(--dur-focus) var(--ease-calm),
      color var(--dur-focus) var(--ease-calm);
  }

  .letter-btn:hover,
  .letter-btn:focus-visible {
    outline: none;
    background: var(--white);
    color: var(--on-white);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(8, var(--poster-w));
    gap: 34px 20px;
    justify-items: start;
  }

  .load-more {
    display: flex;
    justify-content: center;
    padding-top: var(--s16);
  }

  .empty-box {
    padding: var(--s40);
    text-align: center;
    color: var(--text-secondary);
  }

  .empty-box h2 {
    margin: 0 0 8px;
  }

  .empty-box p {
    margin: 0;
  }
</style>
