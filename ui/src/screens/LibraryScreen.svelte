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
  import { tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { restoreFocus } from '../lib/focus.ts';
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

  let items = $state<TitleItem[]>([]);
  let total = $state<number | null>(null);
  let letters = $state<LibraryLetter[]>([]);
  let genres = $state<string[]>([]);
  let loading = $state(true);
  let sentinel = $state<HTMLElement>();

  const PAGE_SIZE = 64;
  // a filter changed under a page in flight: the stale page is dropped
  let generation = 0;

  async function fetchFrom(offset: number, limit: number) {
    const asked = generation;
    loading = true;
    try {
      const res = await api.library({ kind, sort, genre, unwatched, uhd, offset, limit });
      if (asked !== generation) return;
      items = offset === 0 ? res.items : [...items, ...res.items];
      total = res.total;
      letters = res.letters;
      if (res.facets) genres = res.facets.genres;
    } catch {
      if (asked === generation && offset === 0) {
        items = [];
        total = 0;
      }
    } finally {
      if (asked === generation) loading = false;
    }
  }

  async function jump(offset: number) {
    if (offset >= items.length) await fetchFrom(items.length, offset - items.length + PAGE_SIZE);
    await tick();
    const card = document.querySelectorAll<HTMLElement>('.library-grid > *')[offset];
    // a fifth down rather than flush, clear of the bar
    if (card) window.scrollTo({ top: card.getBoundingClientRect().top + window.scrollY - window.innerHeight * 0.2 });
  }

  $effect(() => {
    savedLibraryView.sort = sort;
    savedLibraryView.genre = genre;
    savedLibraryView.unwatched = unwatched;
    savedLibraryView.uhd = uhd;
    generation++;
    void fetchFrom(0, PAGE_SIZE).then(async () => {
      await tick();
      restoreFocus('library');
    });
  });

  // the next page is read as the grid nears its end, never ahead of the remote
  $effect(() => {
    if (!sentinel) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0].isIntersecting && !loading && total !== null && items.length < total) {
          void fetchFrom(items.length, PAGE_SIZE);
        }
      },
      { rootMargin: '0px 0px 800px 0px' },
    );
    observer.observe(sentinel);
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

  <div class="pills" data-focus-section>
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
  {:else if items.length === 0}
    <div class="empty-box glass-panel">
      <h2 class="t-headline">
        {translate(lang, filtered ? 'library.filterEmpty' : 'library.emptyTitle')}
      </h2>
      {#if !filtered}
        <p>{translate(lang, 'library.emptyBody')}</p>
      {/if}
    </div>
  {:else}
    <div class="library-grid">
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
    <div class="sentinel" bind:this={sentinel}></div>
  {/if}

  {#if sort === 'name' && letters.length > 1}
    <div class="letters" data-focus-section>
      {#each letters as l (l.letter)}
        <button type="button" class="letter" onfocus={() => jump(l.offset)} onclick={() => jump(l.offset)}>
          {l.letter}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .library-screen {
    padding: var(--nav-height) var(--gutter) var(--s64);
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
  }

  .sentinel {
    height: 1px;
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
    outline: none;
    transition: transform var(--dur-focus) ease-out;
  }

  .letter:hover,
  .letter:focus-visible {
    background: var(--white);
    color: var(--on-white);
    transform: scale(var(--focus-wide));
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
