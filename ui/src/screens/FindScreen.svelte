<script module lang="ts">
  import type { Find, LibraryResponse } from '../lib/types.ts';

  // the sentence as it was left: `until` is the end of the evening its length was counted to
  const kept: { find: Find; until: number | null } = { find: { kind: 'movie' }, until: null };
</script>

<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatDuration, genreName } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Channel, Lang, LaunchSurface, Programme } from '../lib/types.ts';
  import Menu, { type MenuItem } from '../components/Menu.svelte';
  import Search from '../components/Search.svelte';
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
  // what can be asked for comes with a first page, and stays while the next one is read
  let first = $state.raw<LibraryResponse | null>(null);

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
</script>

<Search {lang} {searchBar} {onOpenTitle} {onPlayChannel}>
  <div class="find-screen">
    <div class="words" data-focus-section="head">
      {#each parts as part, i (i)}
        <Menu label={part.label} trigger="word lit" items={part.items}>
          {part.label}
          <Icon name="open" />
        </Menu>
      {/each}
    </div>
    <p class="count t-tabular">
      {#if first}{translate(lang, `find.count.${kind}`, { n: first.total.toLocaleString(lang) })}{/if}
    </p>

    <TitleGrid {lang} {find} {changes} {onOpenTitle} onList={(page) => (first = { ...first, ...page })}>
      {#snippet empty()}
        <div class="empty">
          <h2 class="t-headline">{translate(lang, narrowed ? 'find.nothing' : 'library.emptyTitle')}</h2>
          <p>{translate(lang, narrowed ? 'find.nothingHint' : 'library.emptyBody')}</p>
        </div>
      {/snippet}
    </TitleGrid>
  </div>
</Search>

<style>
  .find-screen {
    /* the last row keeps the air its band owns, then the grid run-out */
    padding: var(--s40) var(--gutter) calc(var(--s40) + var(--grid-run-out));
  }

  .words {
    display: flex;
    flex-wrap: wrap;
    gap: 1.25rem;
  }

  /* glass over a plain ground: its light without its blur, which would have nothing to blur */
  .words :global(.word) {
    background: var(--glass);
    box-shadow: var(--glass-drop), var(--glass-edge);
    white-space: nowrap;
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

  .count {
    min-height: 1.2em;
    margin: 1.5rem 0 2.5rem;
    padding-left: 0.25rem;
    font-size: 1.75rem;
    color: var(--text-secondary);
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

  @media (max-width: 600px) {
    .find-screen {
      padding: var(--s24) var(--gutter) 0;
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
      margin: 1rem 0 1.5rem;
      font-size: 1.5rem;
    }
  }
</style>
