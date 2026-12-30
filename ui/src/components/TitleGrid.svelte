<script lang="ts">
  import { untrack, type Snippet } from 'svelte';
  import { api, onIndexed } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Find, Lang, LaunchSurface, LibraryResponse, TitleItem } from '../lib/types.ts';
  import PosterCard from './PosterCard.svelte';

  interface Props {
    lang: Lang;
    find: Find;
    /** The host's changes count a write or a scan answered: what is shown is read again past it. */
    changes?: number;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    /** The list landed, with its count and, from its first page, what can be asked for. */
    onList?: (page: LibraryResponse) => void;
    empty: Snippet;
  }

  let { lang, find, changes = 0, onOpenTitle, onList, empty }: Props = $props();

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
  // a page asked for before the list started over is dropped when it lands
  let generation = 0;
  let stopWaiting: (() => void) | undefined;
  const asked = new Set<number>();
  // the words whose titles are shown
  let shown: Find | undefined;

  // Reads `count` pages as one. With none asked for yet the list starts over on them.
  async function read(from: number, count = 1) {
    if (asked.has(from)) return;
    const over = asked.size === 0;
    for (let i = from; i < from + count; i++) asked.add(i);
    const gen = generation;
    const words = find;
    try {
      const res = await api.library({ ...words, offset: from * PAGE_SIZE, limit: count * PAGE_SIZE });
      if (gen !== generation) return;
      let next = pages;
      if (over) {
        if (!res.items.length && res.scan_changes != null) {
          stopWaiting = onIndexed(res.scan_changes, () => {
            asked.clear();
            void read(0);
          });
        }
        // The count can already include titles absent from this first page.
        total = from > 0 || res.items.length ? res.total : 0;
        shown = words;
        onList?.({ ...res, total });
        next = Array.from({ length: Math.ceil(res.total / PAGE_SIZE) }, () => null);
        // a page that answered first is of the list before
        for (const p of asked) if (p < from || p >= from + count) asked.delete(p);
      }
      pages = next.map((p, i) => {
        if (i >= from && i < from + count) return res.items.slice((i - from) * PAGE_SIZE, (i - from + 1) * PAGE_SIZE);
        if (p && Math.abs(i - from) > KEPT_PAGES) {
          asked.delete(i);
          return null;
        }
        return p;
      });
    } catch {
      if (gen !== generation) return;
      if (shown !== words) {
        pages = [];
        total = 0;
      }
      for (let i = from; i < from + count; i++) if (!pages[i]) asked.delete(i);
    }
  }

  interface Blank {
    id: string;
    page: number;
    rows: number;
  }

  // The cells of a page not read: those ending the row the page before began, its whole rows as one block,
  // those beginning its last row.
  function blank(page: number, count: number): Blank[] {
    const start = page * PAGE_SIZE;
    const size = Math.min(PAGE_SIZE, count - start);
    const head = Math.min((columns - (start % columns)) % columns, size);
    const rows = Math.floor((size - head) / columns);
    const cells = Array.from({ length: size - rows * columns }, (_, i): Blank => ({ id: `${page}:${i}`, page, rows: 0 }));
    return [...cells.slice(0, head), ...(rows ? [{ id: `${page}:rows`, page, rows }] : []), ...cells.slice(head)];
  }

  // One list, so that a card going from a page to the one before is the same card; pages read apart can share a title.
  let cells = $derived.by(() => {
    const met = new Set<number>();
    return pages.flatMap((page, p): (TitleItem | Blank)[] => page?.filter((item) => !met.has(item.id) && met.add(item.id)) ?? blank(p, total ?? 0));
  });

  // Under the same words the pages held are read again, their cards on the screen meanwhile.
  $effect(() => {
    void changes;
    const held = find === shown ? untrack(() => [...pages.keys()].filter((p) => pages[p])) : [];
    const [from = 0] = held;
    asked.clear();
    void read(from, (held.at(-1) ?? 0) - from + 1);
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
    {#each cells as cell (cell.id)}
      {#if 'page' in cell}
        <div class={cell.rows ? 'slot' : 'cell'} data-page={cell.page} style:--rows={cell.rows}></div>
      {:else}
        <PosterCard
          item={cell}
          {lang}
          focusKey={`library:${cell.kind}-${cell.id}`}
          onOpen={() => onOpenTitle(cell.id, { surface: 'library' })}
        />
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
