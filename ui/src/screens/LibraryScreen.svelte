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
  import { genreName } from '../lib/format.ts';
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
  let width = $state(0);
  // as many as the style fits at this width
  let columns = $derived(grid && width ? getComputedStyle(grid).gridTemplateColumns.split(' ').length : 8);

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
    const card = grid?.querySelector('.card');
    if (!grid || !card) return;
    const pitch = card.getBoundingClientRect().height + parseFloat(getComputedStyle(grid).rowGap);
    const top = grid.getBoundingClientRect().top + window.scrollY + Math.floor(offset / columns) * pitch;
    window.scrollTo({ top: top - window.innerHeight * 0.2, behavior: 'instant' });
  }

  // a thumb slides along the index: a letter alone is too small to aim at
  let slidOn = -1;
  function slide(e: PointerEvent) {
    if (!e.buttons) return;
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const at = Math.min(letters.length - 1, Math.max(0, Math.floor(((e.clientY - box.top) / box.height) * letters.length)));
    if (at === slidOn && e.type === 'pointermove') return;
    slidOn = at;
    jump(letters[at].offset);
  }

  // The cells of a page not read: those ending the row the page before began, its whole rows as one block,
  // those beginning its last row.
  function blank(page: number, count: number) {
    const start = page * PAGE_SIZE;
    const size = Math.min(PAGE_SIZE, count - start);
    const head = Math.min((columns - (start % columns)) % columns, size);
    return { head, rows: Math.floor((size - head) / columns), tail: (size - head) % columns };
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
    void columns;
    if (!grid) return;
    const observer = new IntersectionObserver(
      (entries) => {
        for (const e of entries) if (e.isIntersecting) void read(Number((e.target as HTMLElement).dataset.page));
      },
      { rootMargin: '800px 0px' },
    );
    for (const slot of grid.querySelectorAll('[data-page]')) observer.observe(slot);
    return () => observer.disconnect();
  });

  let indexed = $derived(sort === 'name' && letters.length > 1);
  let filtered = $derived(genre !== null || unwatched || uhd);
  let genreLabel = $derived(genre === null ? translate(lang, 'library.genre') : genreName(genre, lang));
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
      aria-pressed={!unwatched && !uhd}
      onclick={() => {
        unwatched = false;
        uhd = false;
      }}
    >
      {translate(lang, 'library.filterAll')}
    </button>
    <button type="button" class="chip pill" class:active={unwatched} aria-pressed={unwatched} onclick={() => (unwatched = !unwatched)}>
      {translate(lang, 'library.unwatched')}
    </button>
    <button type="button" class="chip pill" class:active={uhd} aria-pressed={uhd} onclick={() => (uhd = !uhd)}>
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
        ...genres.map((g) => ({ label: genreName(g, lang), checked: g === genre, run: () => (genre = g) })),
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
    <div class="library-grid" class:indexed data-focus-section bind:this={grid} bind:clientWidth={width} style:--columns={columns}>
      {#each pages as page, p}
        {#if page}
          {#each page as item (`${item.kind}-${item.id}`)}
            <PosterCard
              {item}
              {lang}
              focusKey={`library:${item.kind}-${item.id}`}
              onOpen={() => onOpenTitle(item.id, { surface: 'library' })}
            />
          {/each}
        {:else}
          {@const { head, rows, tail } = blank(p, total)}
          {#each { length: head }}<span class="cell" data-page={p}></span>{/each}
          {#if rows}<div class="slot" data-page={p} style:--rows={rows}></div>{/if}
          {#each { length: tail }}<span class="cell" data-page={p}></span>{/each}
        {/if}
      {/each}
    </div>
  {/if}

  {#if indexed}
    <div class="letters" role="group" data-focus-section onpointerdown={slide} onpointermove={slide}>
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

  .lib-head {
    padding-top: var(--s40);
    display: flex;
    align-items: last baseline;
    gap: var(--s24);
  }

  .lib-head h1 {
    margin: 0;
  }

  .count {
    font-size: var(--type-body);
    color: var(--text-muted);
  }

  .pills {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
    padding: var(--s24) 0 var(--s40);
  }

  .pills :global(.pill:not(.active)) {
    color: var(--text-secondary);
  }

  .pills svg {
    width: 1rem;
    height: 1rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .library-grid {
    --poster-w: 100%;
    display: grid;
    /* eight at 1920, beside the index */
    grid-template-columns: repeat(auto-fill, minmax(max(11.75rem, 140px), 1fr));
    --row-gap: var(--s40);
    gap: var(--row-gap) var(--s24);
    container-type: inline-size;
  }

  .indexed {
    margin-right: 3.5rem;
  }

  /* a page not read holds its rows' exact height, so a letter lands where its cards will be */
  .slot {
    grid-column: 1 / -1;
    height: calc(
      var(--rows) * (100cqi - (var(--columns) - 1) * var(--s24)) / var(--columns) * 1.5 + (var(--rows) - 1) * var(--row-gap)
    );
  }

  .cell {
    aspect-ratio: 2 / 3;
  }

  .letters {
    position: fixed;
    right: var(--gutter);
    bottom: var(--overscan);
    width: var(--s40);
    display: flex;
    flex-direction: column;
    align-items: center;
    touch-action: none;
  }

  .letter {
    width: 1.625rem;
    height: 1.625rem;
    border-radius: var(--radius-pill);
    font-size: var(--type-label);
    font-weight: 550;
    line-height: 1.625rem;
    color: var(--text-muted);
  }

  .empty-box {
    padding: var(--s64) var(--s40);
    text-align: center;
    font-size: var(--type-body);
    color: var(--text-secondary);
  }

  .empty-box h2 {
    margin: 0;
  }

  .empty-box p {
    margin: var(--s8) 0 0;
  }

  @media (max-width: 900px) {
    .library-grid {
      grid-template-columns: repeat(auto-fill, minmax(12rem, 1fr));
      --row-gap: var(--s24);
    }

    .pills :global(.pill) {
      min-height: 4.4rem;
    }

    /* a strip as wide as a thumb at the screen's edge */
    .letters {
      right: 0;
      width: 4.4rem;
    }

    .indexed {
      margin-right: calc(4.4rem - var(--gutter));
    }
  }

  @media (max-width: 600px) {
    .library-screen {
      padding-bottom: 10rem;
    }

    .library-grid {
      --s24: 1rem;
      grid-template-columns: repeat(auto-fill, minmax(8.5rem, 1fr));
    }

    .letters {
      bottom: 10rem;
    }
  }

  /* a phone on its side has no height for the alphabet */
  @media (max-height: 480px) {
    .letters {
      display: none;
    }

    .indexed {
      margin-right: 0;
    }
  }
</style>
