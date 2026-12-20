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

  const SORTS: LibrarySort[] = ['recently_added', 'name', 'year'];
</script>

<script lang="ts">
  import { api, onIndexed } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang, LaunchSurface, LibraryLetter, TitleItem } from '../lib/types.ts';
  import Menu from '../components/Menu.svelte';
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

  // One slot per page once the count lands; a page is read when its slot nears the screen, and pages
  // far from the one read last are let go, so a long library keeps a bounded window.
  let pages = $state.raw<(TitleItem[] | null)[]>([]);
  let total = $state<number | null>(null);
  let letters = $state<LibraryLetter[]>([]);
  let genres = $state<string[]>([]);
  let grid = $state<HTMLElement>();

  const PAGE_SIZE = 64;
  const KEPT_PAGES = 3;
  // a page asked for under a filter since left is dropped when it lands
  let generation = 0;
  let stopWaiting: (() => void) | undefined;
  const asked = new Set<number>();

  async function read(page: number) {
    if (asked.has(page)) return;
    asked.add(page);
    const gen = generation;
    try {
      const res = await api.library({ kind, sort, genre, unwatched, uhd, offset: page * PAGE_SIZE, limit: PAGE_SIZE });
      if (gen !== generation) return;
      let next = pages;
      if (page === 0) {
        if (!res.items.length && res.scan_changes != null) {
          stopWaiting = onIndexed(res.scan_changes, () => {
            asked.delete(0);
            void read(0);
          });
        }
        // The count can already include titles absent from this first page.
        total = res.items.length ? res.total : 0;
        letters = res.letters;
        if (res.facets) genres = res.facets.genres;
        next = Array.from({ length: Math.ceil(res.total / PAGE_SIZE) }, () => null);
        asked.clear();
        asked.add(0);
      }
      pages = next.map((p, i) => {
        if (i === page) return res.items;
        if (p && Math.abs(i - page) > KEPT_PAGES) {
          asked.delete(i);
          return null;
        }
        return p;
      });
    } catch {
      if (gen !== generation) return;
      asked.delete(page);
      if (page === 0) {
        pages = [];
        total = 0;
      }
    }
  }

  // a letter scrolls to its row, a fifth down rather than flush, clear of the bar; its page is read on arrival
  function jump(offset: number) {
    const card = grid?.querySelector<HTMLElement>(':scope > :not(.slot)');
    if (!grid || !card) return;
    const pitch = card.offsetHeight + parseFloat(getComputedStyle(grid).rowGap);
    const top = grid.getBoundingClientRect().top + window.scrollY + Math.floor(offset / 8) * pitch;
    window.scrollTo({ top: top - window.innerHeight * 0.2, behavior: 'instant' });
  }

  $effect(() => {
    savedLibraryView.sort = sort;
    savedLibraryView.genre = genre;
    savedLibraryView.unwatched = unwatched;
    savedLibraryView.uhd = uhd;
    asked.clear();
    void read(0);
    return () => {
      generation++;
      stopWaiting?.();
    };
  });

  $effect(() => {
    void pages;
    if (!grid) return;
    const observer = new IntersectionObserver(
      (entries) => {
        for (const e of entries) if (e.isIntersecting) void read(Number((e.target as HTMLElement).dataset.page));
      },
      { rootMargin: '800px 0px' },
    );
    for (const slot of grid.querySelectorAll('.slot')) observer.observe(slot);
    return () => observer.disconnect();
  });

  let filtered = $derived(genre !== null || unwatched || uhd);
  let genreLabel = $derived(genre ?? translate(lang, 'library.genre'));
  let sortLabel = $derived(
    translate(lang, 'library.sortBy', { order: translate(lang, `library.sort.${sort}.inline`) }),
  );
</script>

<div class="library-screen">
  <header class="lib-head">
    <h1 class="t-display">{translate(lang, kind === 'movie' ? 'nav.movies' : 'nav.series')}</h1>
    {#if total !== null}
      <span class="count t-tabular">
        {translate(lang, kind === 'movie' ? 'library.count.movie' : 'library.count.show', {
          n: total.toLocaleString(lang),
        })}
      </span>
    {/if}
  </header>

  <div class="pills" data-focus-section="head">
    <button
      type="button"
      class="chip pill"
      class:active={!unwatched && !uhd}
      onclick={() => {
        unwatched = false;
        uhd = false;
      }}
    >
      {translate(lang, 'library.filterAll')}
    </button>
    <button type="button" class="chip pill" class:active={unwatched} onclick={() => (unwatched = !unwatched)}>
      {translate(lang, 'library.unwatched')}
    </button>
    <button type="button" class="chip pill" class:active={uhd} onclick={() => (uhd = !uhd)}>
      {translate(lang, 'library.uhd')}
    </button>
    {#snippet pill(label: string)}
      {label}
      <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 6l5 5 5-5" /></svg>
    {/snippet}
    <Menu
      label={genreLabel}
      trigger={genre === null ? 'chip pill' : 'chip pill active'}
      items={[
        { label: translate(lang, 'library.allGenres'), checked: genre === null, run: () => (genre = null) },
        ...genres.map((g) => ({ label: g, checked: g === genre, run: () => (genre = g) })),
      ]}
    >
      {@render pill(genreLabel)}
    </Menu>
    <Menu
      label={sortLabel}
      trigger="chip pill"
      items={SORTS.map((s) => ({ label: translate(lang, `library.sort.${s}`), checked: s === sort, run: () => (sort = s) }))}
    >
      {@render pill(sortLabel)}
    </Menu>
  </div>

  {#if total === null}
    <p class="t-label">{translate(lang, 'common.loading')}</p>
  {:else if total === 0}
    <div class="empty-box glass-panel">
      <h2 class="t-headline">
        {translate(lang, filtered ? 'library.filterEmpty' : 'library.emptyTitle')}
      </h2>
      {#if !filtered}
        <p>{translate(lang, 'library.emptyBody')}</p>
      {/if}
    </div>
  {:else}
    <div class="library-grid" bind:this={grid}>
      {#each pages as page, p}
        {#if page}
          {#each page as item (`${item.kind}-${item.id}`)}
            <PosterCard
              {item}
              {lang}
              focusKey={`library:${item.kind}-${item.id}`}
              caption={false}
              onOpen={() => onOpenTitle(item.id, { surface: 'library' })}
            />
          {/each}
        {:else}
          <div class="slot" data-page={p} style:--rows={Math.ceil(Math.min(PAGE_SIZE, total - p * PAGE_SIZE) / 8)}></div>
        {/if}
      {/each}
    </div>
  {/if}

  {#if sort === 'name' && letters.length > 1}
    <div class="letters" data-focus-section>
      {#each letters as l (l.letter)}
        <button type="button" class="letter lit" onfocus={() => jump(l.offset)} onclick={() => jump(l.offset)}>
          {l.letter}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .library-screen {
    /* the last row keeps the air its band owns, then the grid run-out */
    padding: var(--nav-height) var(--gutter) calc(var(--s40) + var(--grid-run-out));
  }

  /* the bar band's run-out above, and the taller line box SwiftUI gives the display face below */
  .lib-head {
    padding: 33px 0 12px;
    display: flex;
    align-items: last baseline;
    justify-content: space-between;
    gap: var(--s24);
  }

  .lib-head h1 {
    margin: 0;
  }

  .count {
    font-size: var(--type-body);
    color: var(--text-secondary);
  }

  .pills {
    display: flex;
    gap: var(--s16);
    padding: var(--s24) 0 var(--s40);
  }

  .pills :global(.pill) {
    padding: 16px 32px;
    font-weight: 600;
  }

  .pills svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  /* eight columns beside the index's column and the air before it */
  .library-grid {
    --poster-w: 100%;
    display: grid;
    grid-template-columns: repeat(8, 1fr);
    gap: var(--s40) var(--s24);
    margin-right: calc(var(--s40) + var(--s16));
    container-type: inline-size;
  }

  /* a page not read holds its rows' exact height, so a letter lands where its cards will be */
  .slot {
    grid-column: 1 / -1;
    height: calc(var(--rows) * (100cqi - 7 * var(--s24)) / 8 * 1.5 + (var(--rows) - 1) * var(--s40));
  }

  .letters {
    position: fixed;
    right: var(--gutter);
    bottom: var(--pill-top);
    width: var(--s40);
    display: flex;
    flex-direction: column;
    align-items: center;
  }

  .letter {
    width: 26px;
    height: 26px;
    border-radius: var(--radius-pill);
    font-size: var(--type-label);
    font-weight: 600;
    line-height: 26px;
    color: var(--text);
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
