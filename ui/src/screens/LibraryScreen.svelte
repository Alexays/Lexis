<script module lang="ts">
  import type { LibrarySort } from '../lib/types.ts';

  type KindFilter = 'all' | 'movie' | 'show';

  const savedLibraryView: {
    kind: KindFilter;
    sort: LibrarySort;
    genre: string | null;
    unwatched: boolean;
    uhd: boolean;
  } = {
    kind: 'all',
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
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
  }

  let { lang, onOpenTitle }: Props = $props();

  let kind = $state<KindFilter>(savedLibraryView.kind);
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
      if (kind === 'all') {
        const [movies, shows] = await Promise.all([
          api.library({ kind: 'movie', sort, genre, unwatched, uhd, offset: 0, limit: 120 }),
          api.library({ kind: 'show', sort, genre, unwatched, uhd, offset: 0, limit: 120 }),
        ]);
        const merged = [...movies.items, ...shows.items];
        if (sort === 'name') {
          merged.sort((a, b) => a.name.localeCompare(b.name));
        } else if (sort === 'year') {
          merged.sort((a, b) => (b.year ?? 0) - (a.year ?? 0) || a.name.localeCompare(b.name));
        }
        items = merged;
        total = movies.total + shows.total;
        letters = [];
        const genreSet = new Set<string>([
          ...(movies.facets?.genres ?? []),
          ...(shows.facets?.genres ?? []),
        ]);
        facets = {
          genres: Array.from(genreSet).sort((a, b) => a.localeCompare(b)),
          min_year: movies.facets?.min_year ?? shows.facets?.min_year ?? null,
          max_year: movies.facets?.max_year ?? shows.facets?.max_year ?? null,
        };
      } else {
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
      }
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
    if (kind === 'all') return;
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
    savedLibraryView.kind = kind;
    savedLibraryView.sort = sort;
    savedLibraryView.genre = genre;
    savedLibraryView.unwatched = unwatched;
    savedLibraryView.uhd = uhd;
    void fetchLibrary(true);
  });
</script>

<div class="library-screen">
  <header class="lib-head">
    <div class="head-left">
      <h1 class="t-title">{translate(lang, 'nav.library')}</h1>
      <span class="count-pill t-tabular">
        {translate(lang, 'library.count', { n: total })}
      </span>
    </div>

    <div class="kind-tabs">
      {#each (['all', 'movie', 'show'] as const) as k (k)}
        <button
          type="button"
          class="chip"
          class:active={kind === k}
          onclick={() => {
            kind = k;
            genre = null;
          }}
        >
          {translate(lang, k === 'all' ? 'common.all' : k === 'movie' ? 'common.movies' : 'common.series')}
        </button>
      {/each}
    </div>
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

  {#if kind !== 'all' && sort === 'name' && letters.length > 1}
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
          onOpen={() => onOpenTitle(item.id, { surface: 'library' })}
        />
      {/each}
    </div>

    {#if kind !== 'all' && items.length < total}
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

  .head-left {
    display: flex;
    align-items: baseline;
    gap: 14px;
  }

  .head-left h1 {
    margin: 0;
  }

  .count-pill {
    font-size: 13.5px;
    color: var(--text-muted);
  }

  .kind-tabs {
    display: flex;
    gap: 8px;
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
    grid-template-columns: repeat(auto-fill, minmax(var(--poster-w), 1fr));
    gap: var(--s24) var(--s16);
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
