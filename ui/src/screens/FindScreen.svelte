<script module lang="ts">
  import type { Find, LibraryResponse } from '../lib/types.ts';

  // the sentence as it was left: `until` is the end of the evening its length was counted to
  const kept: { find: Find; until: number | null } = { find: { kind: 'movie' }, until: null };
</script>

<script lang="ts">
  import { tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { formatDuration, genreName } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Channel, Lang, LaunchSurface, Programme } from '../lib/types.ts';
  import Menu, { type MenuItem } from '../components/Menu.svelte';
  import TitleGrid from '../components/TitleGrid.svelte';
  import Icon from '../components/Icon.svelte';

  interface Props {
    lang: Lang;
    changes?: number;
    /** The system has a search bar of its own. */
    searchBar?: boolean;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    /** Given with a playlist alone. */
    /** Plays it, or tells of a programme of it to come. */
    onPlayChannel?: (channel: Channel, to?: Programme) => void;
  }

  let { lang, changes, searchBar, onOpenTitle, onPlayChannel }: Props = $props();

  let find = $state.raw(kept.find);
  let until = $state(kept.until);
  let endsAt = $state<number | null>(null);
  let first = $state.raw<LibraryResponse | null>(null);
  // what can be asked for comes with a first page, and stays while the next one is read
  let searching = $state(false);
  let button = $state<HTMLButtonElement>();
  let search = $state<HTMLElement>();

  // Lengths worth a choice, in minutes: of a film, or of a series' episode.
  const LENGTHS = { movie: [90, 120], show: [30, 60] };
  // under this much of the evening left, nothing would fit
  const SHORTEST = { movie: 75, show: 20 };

  let kind = $derived(find.kind ?? 'movie');
  // the words about a series are feminine in French: the first of their two forms
  let f = $derived(kind === 'show' ? 1 : 2);

  function say(change: Partial<Find>, end: number | null = until) {
    find = { ...find, ...change };
    until = end;
    kept.find = find;
    kept.until = end;
  }

  const minutesTo = (end: number) => Math.floor((end * 1000 - Date.now()) / 60_000);
  const clock = (end: number) => new Date(end * 1000).toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' });

  void api
    .evening()
    .then(({ ends_at }) => {
      endsAt = ends_at;
      // counted to an evening since over
      if (until !== null && until !== ends_at) say({ max_minutes: undefined }, null);
    })
    .catch(() => {});

  const mood = (key?: string) => translate(lang, key ? `find.mood.${key}` : 'find.anyMood', { f });
  const genre = (tag: string) => translate(lang, 'find.genre', { genre: genreName(tag, lang).toLocaleLowerCase(lang) });
  const length = (minutes?: number) =>
    minutes ? translate(lang, 'find.under', { time: formatDuration(minutes * 60, lang) }) : translate(lang, 'find.anyLength');

  // the four parts of the sentence: what each says, and what else it could
  let parts = $derived.by((): { label: string; items: MenuItem[] }[] => {
    const before = endsAt !== null && minutesTo(endsAt) >= SHORTEST[kind] ? endsAt : null;
    return [
      {
        label: translate(lang, `find.${kind}`),
        items: (['movie', 'show'] as const).map((k) => ({
          label: translate(lang, `find.${k}`),
          checked: k === kind,
          // a genre and a length are those of a kind
          run: () => k !== kind && say({ kind: k, genre: undefined, max_minutes: undefined }, null),
        })),
      },
      {
        label: find.genre ? genre(find.genre) : mood(find.mood),
        items: [
          { label: mood(), checked: !find.mood && !find.genre, run: () => say({ mood: undefined, genre: undefined }) },
          ...(first?.moods ?? []).map((key) => ({
            label: mood(key),
            checked: key === find.mood,
            run: () => say({ mood: key, genre: undefined }),
          })),
          ...(first?.genres?.length ? [{ label: translate(lang, 'find.genres') }] : []),
          ...(first?.genres ?? []).map((tag) => ({
            label: genreName(tag, lang).toLocaleLowerCase(lang),
            checked: tag === find.genre,
            run: () => say({ mood: undefined, genre: tag }),
          })),
        ],
      },
      {
        label: translate(lang, find.unwatched ? 'find.unseen' : 'find.seenOrNot', { f }),
        items: [false, true].map((unwatched) => ({
          label: translate(lang, unwatched ? 'find.unseen' : 'find.seenOrNot', { f }),
          checked: unwatched === !!find.unwatched,
          run: () => say({ unwatched }),
        })),
      },
      {
        label: until === null ? length(find.max_minutes) : translate(lang, 'find.before', { time: clock(until), f }),
        items: [
          ...[undefined, ...LENGTHS[kind]].map((max_minutes) => ({
            label: length(max_minutes),
            checked: until === null && find.max_minutes === max_minutes,
            run: () => say({ max_minutes }, null),
          })),
          ...(before === null
            ? []
            : [
                {
                  label: translate(lang, 'find.before', { time: clock(before), f }),
                  checked: until === before,
                  run: () => say({ max_minutes: minutesTo(before) }, before),
                },
              ]),
        ],
      },
    ];
  });

  let narrowed = $derived(!!(find.genre || find.mood || find.unwatched || find.max_minutes));

  async function leaveSearch() {
    searching = false;
    await tick();
    button?.focus();
  }

  // back closes the search before it leaves the screen
  $effect(() => {
    const back = (event: Event) => (event.preventDefault(), void leaveSearch());
    search?.addEventListener('back', back);
    return () => search?.removeEventListener('back', back);
  });
</script>

{#if searching}
  <div bind:this={search}>
    {#await import('../components/Search.svelte') then { default: Search }}
      <Search {lang} {searchBar} {onOpenTitle} {onPlayChannel} onClose={leaveSearch} />
    {:catch}
      <p class="t-label">{translate(lang, 'common.notLoaded')}</p>
    {/await}
  </div>
{/if}
<!-- kept under the search, which gives it back as it was -->
<div class="find-screen" hidden={searching}>
  <div class="words" data-focus-section="head">
    {#each parts as part, i (i)}
      <Menu label={part.label} trigger="word lit" items={part.items}>
        {part.label}
        <Icon name="open" />
      </Menu>
    {/each}
  </div>
  <!-- a section across the screen: down from any word finds the search -->
  <div class="found" data-focus-section>
    <p class="count t-tabular">
      {#if first}{translate(lang, `find.count.${kind}`, { n: first.total.toLocaleString(lang) })}{/if}
    </p>
    <button type="button" class="title lit" bind:this={button} onclick={() => (searching = true)}>
      <Icon name="search" />
      {translate(lang, 'find.title')}
    </button>
  </div>

  <TitleGrid {lang} {find} {changes} {onOpenTitle} onList={(page) => (first = { ...first, ...page })}>
    {#snippet empty()}
      <div class="empty">
        <h2 class="t-headline">{translate(lang, narrowed ? 'find.nothing' : 'library.emptyTitle')}</h2>
        <p>{translate(lang, narrowed ? 'find.nothingHint' : 'library.emptyBody')}</p>
      </div>
    {/snippet}
  </TitleGrid>
</div>

<style>
  .find-screen {
    /* the last row keeps the air its band owns, then the grid run-out */
    padding: calc(var(--nav-height) + 3.75rem) var(--gutter) calc(var(--s40) + var(--grid-run-out));
  }

  .words {
    display: flex;
    flex-wrap: wrap;
    gap: 1.25rem;
  }

  /* glass over a plain ground: its light without its blur, which would have nothing to blur */
  .words :global(.word),
  .title {
    background: var(--glass);
    box-shadow: var(--glass-drop), var(--glass-edge);
    white-space: nowrap;
  }

  .words :global(.word) {
    display: inline-flex;
    align-items: center;
    gap: 0.875rem;
    height: 5.25rem;
    padding: 0 1.25rem 0.125rem 1.5rem;
    border-radius: 1.375rem;
    font-family: var(--font-display);
    font-size: 3.375rem;
    --icon: 0.65em;
    font-weight: 650;
    letter-spacing: -0.035em;
  }

  .words :global(.word[aria-expanded='true']) {
    background: rgb(255 255 255 / 0.26);
  }

  .found {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s16);
    margin: 2rem 0 4rem;
  }

  .count {
    margin: 0;
    padding-left: 0.25rem;
    font-size: 1.75rem;
    color: var(--text-secondary);
  }

  .title {
    display: flex;
    align-items: center;
    gap: 0.875rem;
    height: 4.75rem;
    padding: 0 2.25rem;
    border-radius: var(--radius-pill);
    font-size: 1.625rem;
    font-weight: 600;
  }

  .empty {
    padding: var(--s64) 0;
    font-size: var(--type-body);
    color: var(--text-secondary);
  }

  .empty h2 {
    margin: 0;
  }

  .empty p {
    margin: var(--s8) 0 0;
  }

  @media (max-width: 900px) {
    .find-screen {
      padding-top: calc(var(--nav-height) + 3rem);
    }

    .found {
      margin-bottom: 2.5rem;
    }
  }

  @media (max-width: 600px) {
    .find-screen {
      padding: var(--nav-height) var(--gutter) var(--level-foot);
    }

    .found {
      margin: 1rem 0 1.5rem;
    }

    .words {
      gap: 0.75rem;
    }

    .words :global(.word) {
      height: 4.6rem;
      gap: 0.625rem;
      padding: 0 0.875rem 0.125rem 1.125rem;
      border-radius: 1.25rem;
      font-size: 2.375rem;
    }

    .count {
      font-size: 1.5rem;
    }

    .title {
      padding: 0 1.75rem;
      font-size: 1.5rem;
    }
  }
</style>
