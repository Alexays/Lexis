<script lang="ts">
  import type { Snippet } from 'svelte';
  import { api, onIndexed } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Find, Lang, LaunchSurface, LibraryResponse, TitleItem } from '../lib/types.ts';
  import PosterCard from './PosterCard.svelte';

  interface Props {
    lang: Lang;
    find: Find;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    /** The first page landed, with the count and what can be asked for. */
    onFirst?: (page: LibraryResponse) => void;
    empty: Snippet;
  }

  let { lang, find, onOpenTitle, onFirst, empty }: Props = $props();

  // One slot per page once the count lands; a page is read when its slot nears the screen, and pages
  // far from the one read last are let go, so a long library keeps a bounded window.
  let pages = $state.raw<(TitleItem[] | null)[]>([]);
  let total = $state<number | null>(null);
  let grid = $state<HTMLElement>();
  let width = $state(0);
  // as many as the style fits at this width
  let columns = $derived(grid && width ? getComputedStyle(grid).gridTemplateColumns.split(' ').length : 8);

  // three rows of a television: what is in view, and no more drawn at once
  const PAGE_SIZE = 24;
  const KEPT_PAGES = 5;
  // a page asked for under words since changed is dropped when it lands
  let generation = 0;
  let stopWaiting: (() => void) | undefined;
  const asked = new Set<number>();

  async function read(page: number) {
    if (asked.has(page)) return;
    asked.add(page);
    const gen = generation;
    try {
      const res = await api.library({ ...find, offset: page * PAGE_SIZE, limit: PAGE_SIZE });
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
        onFirst?.({ ...res, total });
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

  // The cells of a page not read: those ending the row the page before began, its whole rows as one block,
  // those beginning its last row.
  function blank(page: number, count: number) {
    const start = page * PAGE_SIZE;
    const size = Math.min(PAGE_SIZE, count - start);
    const head = Math.min((columns - (start % columns)) % columns, size);
    return { head, rows: Math.floor((size - head) / columns), tail: (size - head) % columns };
  }

  $effect(() => {
    void find;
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
</script>

{#if total === null}
  <p class="t-label late">{translate(lang, 'common.loading')}</p>
{:else if total === 0}
  {@render empty()}
{:else}
  <div class="title-grid" data-focus-section="head" bind:this={grid} bind:clientWidth={width} style:--columns={columns}>
    {#each pages as page, p}
      {#if page}
        {#each page as item (item.id)}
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

<style>
  .title-grid {
    --poster-w: 100%;
    --row-gap: 1.625rem;
    display: grid;
    /* eight at 1920 */
    grid-template-columns: repeat(auto-fill, minmax(max(11.75rem, 140px), 1fr));
    gap: var(--row-gap) var(--s24);
    container-type: inline-size;
  }

  /* a page not read holds its rows' exact height, so nothing moves when its cards land */
  .slot {
    grid-column: 1 / -1;
    height: calc(
      var(--rows) * (100cqi - (var(--columns) - 1) * var(--s24)) / var(--columns) * 1.5 + (var(--rows) - 1) * var(--row-gap)
    );
  }

  .cell {
    aspect-ratio: 2 / 3;
  }

  @media (max-width: 900px) {
    .title-grid {
      grid-template-columns: repeat(auto-fill, minmax(12rem, 1fr));
      --row-gap: var(--s24);
    }
  }

  @media (max-width: 600px) {
    .title-grid {
      --s24: 1rem;
      grid-template-columns: repeat(auto-fill, minmax(8.5rem, 1fr));
    }
  }
</style>
