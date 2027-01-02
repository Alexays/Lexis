<script lang="ts">
  import { onDestroy, tick, type Snippet } from 'svelte';
  import { api } from '../lib/api.ts';
  import { firstIn } from '../lib/focus.ts';
  import { formatDuration, formatEpisodeCode, genreName } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { AskFilters, AskResult, Channel, Lang, LaunchSurface, LiveFound, Programme, SearchHit, SearchResults } from '../lib/types.ts';

  import PosterCard from './PosterCard.svelte';
  import TitleGrid from './TitleGrid.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    lang: Lang;
    /** The system stands its own over the field. */
    searchBar?: boolean;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    /** Given with a playlist alone, whose channels and programmes are then searched too. */
    /** Plays it, or tells of a programme of it to come. */
    onPlayChannel?: (channel: Channel, to?: Programme) => void;
    /** What stands under the field while nothing is asked, kept as it was under an answer. */
    children?: Snippet;
  }

  let { lang, searchBar = false, onOpenTitle, onPlayChannel, children }: Props = $props();

  // a mouse or a finger comes with a keyboard of its own; a remote types on the one drawn here
  const pointer = matchMedia('(hover: hover) or (pointer: coarse)').matches;
  const LETTERS = 'abcdefghijklmnopqrstuvwxyz'.split('');
  const SYMBOLS = "1234567890-'&.,:!?".split('');
  // stored as the tvOS app writes them: joined by newline, percent-encoded
  const RECENT_KEY = 'search.recent.v1';
  // one-value heading, several-values heading, and the value's name in the one-value string
  const HEADINGS: Record<SearchHit['reason']['kind'], [string, string, string]> = {
    name: ['', 'search.titles', ''],
    cast: ['search.withActor', 'search.inCast', 'name'],
    director: ['search.byDirector', 'search.inDirection', 'name'],
    crew: ['search.byCrew', 'search.inCrew', 'name'],
    genre: ['search.inGenre', 'search.byGenre', 'genre'],
    episode: ['search.inEpisode', 'search.inEpisodes', 'episode'],
  };

  let query = $state('');
  let symbols = $state(false);
  /** One letter typed alone is the index, every title beginning with it by name: shown until words are answered. */
  let letter = $state('');
  /** The query the results on screen belong to, not the one being typed. */
  let ran = $state('');
  let results = $state<SearchResults | null>(null);
  let error = $state('');
  let pending = $state(false);
  let live = $state.raw<LiveFound | null>(null);
  let LiveHits = $state.raw<typeof import('./LiveHits.svelte').default>();
  let ask = $state<AskResult | null>(null);
  let askPending = $state(false);
  let recent = $state<string[]>(loadRecent());
  // the recent query picked, or the one Enter was pressed on: the focus goes to the first card it finds
  let picked = '';
  // the query on screen matched whole and found something: worth offering again
  let keepable = false;

  function loadRecent(): string[] {
    try {
      const stored = localStorage.getItem(RECENT_KEY);
      return stored ? decodeURIComponent(stored).split('\n').filter(Boolean) : [];
    } catch {
      return [];
    }
  }

  function saveRecent() {
    try {
      localStorage.setItem(RECENT_KEY, encodeURIComponent(recent.join('\n')));
    } catch {
      // a private window keeps no history
    }
  }

  /** Keeps the query on screen among the recent ones, in place of any it extends. */
  function remember() {
    if (!keepable) return;
    keepable = false;
    const kept = recent.filter((r) => !ran.toLowerCase().startsWith(r.toLowerCase()));
    recent = [ran, ...kept].slice(0, 6);
    saveRecent();
  }

  onDestroy(remember);

  let screen: HTMLElement;
  let entry: HTMLElement;
  let list: HTMLElement;
  let browse: HTMLElement;

  function clear() {
    remember();
    query = picked = '';
    window.scrollTo({ top: 0, behavior: 'instant' });
    entry.querySelector<HTMLElement>(pointer || searchBar ? 'input' : '.key')?.focus({ preventScroll: true });
  }

  // back empties the field before it leaves the screen
  $effect(() => {
    const back = (event: Event) => query && (event.preventDefault(), clear());
    screen.addEventListener('back', back);
    return () => screen.removeEventListener('back', back);
  });

  // One search per pause in the typing and a longer one for the same words read as a wish.
  $effect(() => {
    const typed = query.trim();
    keepable = false;
    if (typed.length < 2) {
      letter = /[\p{L}\d]/u.test(typed) ? typed : '';
      results = live = null;
      ask = null;
      error = '';
      ran = '';
      pending = false;
      askPending = false;
      return;
    }
    pending = true;
    askPending = true;
    const searching = setTimeout(() => void search(typed), 250);
    const asking = setTimeout(() => void runAsk(() => api.ask(typed), typed), 700);
    return () => {
      clearTimeout(searching);
      clearTimeout(asking);
    };
  });

  async function search(typed: string) {
    const coming = onPlayChannel ? findLive(typed) : null;
    let found: SearchResults | null = null;
    let failed = '';
    try {
      found = await api.search(typed, 60);
    } catch (e) {
      failed = e instanceof Error ? e.message : String(e);
    }
    // undefined while it is awaited
    const early = await Promise.race([coming, undefined]);
    if (typed !== query.trim()) return;
    if (early !== undefined) live = early;
    results = found;
    error = failed;
    keepable = !!found && found.hits.length > 0 && !found.relaxed || !!early;
    ran = typed;
    letter = '';
    pending = false;
    void land();
    if (early !== undefined) return;
    const late = await coming;
    if (typed !== query.trim()) return;
    keepable ||= !!late;
    // the titles read meanwhile stay where they are
    const still = window.scrollY || list.contains(document.activeElement) ? list.querySelector(':scope > .group-head') : null;
    const top = still?.getBoundingClientRect().top ?? 0;
    live = late;
    await tick();
    if (still) window.scrollBy({ top: still.getBoundingClientRect().top - top, behavior: 'instant' });
    void land();
  }

  async function findLive(words: string): Promise<LiveFound | null> {
    try {
      const [found, hits] = await Promise.all([api.liveFind(words), import('./LiveHits.svelte')]);
      LiveHits = hits.default;
      return found.channels.length || found.programmes.length ? found : null;
    } catch {
      // the titles found still stand
      return null;
    }
  }

  async function land() {
    await tick();
    // back among the letters meanwhile, the remote stays there
    if (searchBar && entry.contains(document.activeElement)) picked = '';
    const card = picked && picked === query && document.querySelector<HTMLElement>('.found .card');
    if (!card) return;
    picked = '';
    card.focus();
  }

  async function runAsk(call: () => Promise<AskResult>, typed: string) {
    askPending = true;
    let answer: AskResult | null = null;
    try {
      answer = await call();
    } catch {
      // the names found still stand
    }
    if (typed !== query.trim()) return;
    ask = answer;
    askPending = false;
    void land();
  }

  function pick(text: string) {
    query = picked = text;
  }

  function type(text: string) {
    query += text;
  }

  function onKeysDown(e: KeyboardEvent) {
    if (e.key === 'Backspace' && query) {
      query = query.slice(0, -1);
    } else if (e.key === 'Backspace') {
      return;
    } else if (e.key.length === 1 && !e.metaKey && !e.ctrlKey && !e.altKey) {
      type(e.key);
    } else {
      return;
    }
    // the keyboard edits: back and the focused key's own press stay out of it
    e.preventDefault();
    e.stopPropagation();
  }

  // Enter in the field goes to the first card found, now or once it lands
  function go(e: KeyboardEvent) {
    if (e.key !== 'Enter' || query.trim().length < 2) return;
    e.preventDefault();
    picked = query;
    if (!pending) void land();
  }

  function open(id: number, surface: 'search' | 'ask') {
    remember();
    onOpenTitle(id, { surface });
  }

  function watch(channel: Channel, to?: Programme) {
    remember();
    onPlayChannel?.(channel, to);
  }

  let groups = $derived.by(() => {
    const out: { kind: SearchHit['reason']['kind']; values: Set<string>; hits: SearchHit[] }[] = [];
    for (const hit of results?.hits ?? []) {
      const r = hit.reason;
      const value =
        r.kind === 'cast' || r.kind === 'director' || r.kind === 'crew'
          ? r.who
          : r.kind === 'genre'
            ? genreName(r.what, lang)
            : r.kind === 'episode'
              ? [formatEpisodeCode(r.season, r.episode, lang), r.name].filter(Boolean).join(' · ')
              : '';
      let group = out.find((g) => g.kind === r.kind);
      if (!group) out.push((group = { kind: r.kind, values: new Set(), hits: [] }));
      group.values.add(value);
      group.hits.push(hit);
    }
    // one actor or one genre names itself; several fall back to the plain word
    return out.map((g) => {
      const [one, many, param] = HEADINGS[g.kind];
      const only = g.values.size === 1 ? [...g.values][0] : '';
      return { ...g, heading: one && only ? translate(lang, one, { [param]: only }) : translate(lang, many) };
    });
  });

  let chips = $derived.by(() => {
    const f = ask?.filters;
    if (!f) return [];
    const list: { label: string; without: AskFilters }[] = [];
    if (f.kind) list.push({ label: translate(lang, f.kind === 'movie' ? 'ask.movies' : 'ask.shows'), without: { ...f, kind: null } });
    if (f.unseen) list.push({ label: translate(lang, 'ask.unseen'), without: { ...f, unseen: false } });
    if (f.rewatch) list.push({ label: translate(lang, 'ask.rewatch'), without: { ...f, rewatch: false } });
    if (f.max_minutes != null) {
      const time = formatDuration(f.max_minutes * 60, lang);
      list.push({ label: translate(lang, 'ask.length', { time }), without: { ...f, max_minutes: null } });
    }
    if (f.tonight) list.push({ label: translate(lang, 'ask.tonight'), without: { ...f, tonight: false } });
    if (f.decade != null) list.push({ label: translate(lang, 'ask.decade', { decade: f.decade }), without: { ...f, decade: null } });
    for (const person of f.people) {
      const people = f.people.filter((p) => p !== person);
      list.push({ label: translate(lang, 'ask.person', { name: person }), without: { ...f, people } });
    }
    if (f.mood) list.push({ label: translate(lang, `mood.${f.mood}`), without: { ...f, mood: null } });
    if (f.text) list.push({ label: translate(lang, 'ask.words', { text: f.text }), without: { ...f, text: '' } });
    return list;
  });

  // what the remote stood on goes out of sight under the answer, which has it then
  $effect(() => {
    if (answered && browse.contains(document.activeElement)) (firstIn(list) ?? firstIn(entry))?.focus({ preventScroll: true });
  });

  let lettered = $derived({ initial: letter });
  let asked = $derived(ran !== '');
  let answered = $derived(asked || letter !== '');
  let ideas = $derived(ask?.items.slice(0, 16) ?? []);
  // words that match no title whole read as a wish: its answer comes first, the loose matches wait for it
  let guessing = $derived(askPending && !!results?.relaxed);
</script>

<div class="search-screen" bind:this={screen}>
  <div class="entry" class:system={searchBar} bind:this={entry}>
    {#if searchBar}
      <input
        type="search"
        bind:value={query}
        placeholder={translate(lang, onPlayChannel ? 'search.placeholderLive' : 'search.placeholder')}
        aria-label={translate(lang, 'find.title')}
      />
    {:else}
      <label class="field-row glass-panel">
        <Icon name="search" />
        <!-- out of the arrows' reach where the remote types on the keys below -->
        <input
          class="query"
          type="text"
          tabindex={pointer ? 0 : -1}
          enterkeyhint="search"
          spellcheck="false"
          autocomplete="off"
          bind:value={query}
            onkeydown={go}
          placeholder={translate(lang, onPlayChannel ? 'search.placeholderLive' : 'search.placeholder')}
          aria-label={translate(lang, 'find.title')}
        />
        {#if pointer && query}
          <button type="button" class="clear lit" aria-label={translate(lang, 'search.erase')} onclick={clear}>
            <Icon name="close" />
          </button>
        {/if}
      </label>
      {#if !pointer}
        <div class="keys" role="toolbar" tabindex="-1" aria-label={translate(lang, 'search.keyboard')} onkeydown={onKeysDown}>
          <button type="button" class="mod lit" onclick={() => (symbols = !symbols)}>{symbols ? 'abc' : '123'}</button>
          <button type="button" class="mod lit" onclick={() => type(' ')}>{translate(lang, 'search.space')}</button>
          <div class="letters">
            {#each symbols ? SYMBOLS : LETTERS as k (k)}
              <button type="button" class="key lit" onclick={() => type(k)}>{k}</button>
            {/each}
          </div>
          <button type="button" class="mod lit" aria-label={translate(lang, 'search.erase')} onclick={() => (query = query.slice(0, -1))}>
            <Icon name="erase" />
          </button>
        </div>
      {/if}
    {/if}
  </div>

  <div bind:this={browse} hidden={answered}>
    {#if recent.length}
      <div class="chip-row recent" role="group" aria-label={translate(lang, 'search.recent')} data-focus-section>
        {#each recent as r (r)}
          <button type="button" class="chip" onclick={() => pick(r)}>{r}</button>
        {/each}
        <button
          type="button"
          class="chip"
          onclick={() => {
            recent = [];
            saveRecent();
          }}>{translate(lang, 'search.clearRecent')}</button
        >
      </div>
    {/if}
    {@render children?.()}
  </div>

  <div class="found" bind:this={list} hidden={!answered}>
    {#if live && LiveHits}<LiveHits {lang} found={live} onPick={watch} />{/if}
    {#if error}
      <p class="note error">{error}</p>
      <button type="button" class="btn" onclick={() => void search(query.trim())}>{translate(lang, 'common.retry')}</button>
    {:else if (results?.hits.length && !guessing) || ideas.length}
      {#if results?.relaxed}
        {@render wish()}
        <p class="note">{translate(lang, 'search.relaxed', { query: ran })}</p>
      {/if}
      {#each groups as g (g.kind)}
        <h2 class="t-row-title group-head">{g.heading}</h2>
        <div class="grid" data-focus-section>
          {#each g.hits as hit (hit.item.id)}
            <PosterCard item={hit.item} {lang} onOpen={() => open(hit.item.id, 'search')} />
          {/each}
        </div>
      {/each}
      {#if !results?.relaxed}{@render wish()}{/if}
    {:else if letter}
      <h2 class="t-title group-head">{translate(lang, 'search.letter', { letter: letter.toUpperCase() })}</h2>
      <TitleGrid {lang} find={lettered} {onOpenTitle}>
        {#snippet empty()}<p class="note">{translate(lang, 'find.nothing')}</p>{/snippet}
      </TitleGrid>
    {:else if askPending || guessing}
      <!-- the remote waits here for what it picked, not among the letters -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <p class="note reads" tabindex={searchBar ? 0 : undefined}>{translate(lang, 'search.pending')}</p>
    {:else if !live}
      <h2 class="t-title empty">{translate(lang, 'search.empty', { query: ran })}</h2>
      <p class="note">{translate(lang, 'search.hint')}</p>
    {/if}
  </div>
</div>

<!-- what the words ask for, as the host read them, each reading there to take away -->
{#snippet wish()}
  {#if ideas.length}
    <h2 class="t-row-title group-head">{translate(lang, 'search.ideas')}</h2>
    {#if chips.length}
      <div class="chip-row" data-focus-section>
        {#each chips as c (c.label)}
          <button
            type="button"
            class="chip active"
            aria-label={translate(lang, 'search.askRemove', { filter: c.label })}
            onclick={() => void runAsk(() => api.askWith(c.without), query.trim())}
            >{c.label}<Icon name="close" /></button
          >
        {/each}
      </div>
    {/if}
    <div class="grid" data-focus-section>
      {#each ideas as item (item.id)}
        <PosterCard {item} {lang} onOpen={() => open(item.id, 'ask')} />
      {/each}
    </div>
  {/if}
{/snippet}

<style>
  .search-screen {
    padding: calc(var(--nav-height) + var(--s40)) 0 var(--s64);
  }

  .entry {
    padding: 0 var(--gutter);
  }

  /* the system's search bar takes its place, 320 points with two lines of letters: its words have 16 over them, the
     rule that ends it 28 under it */
  .entry.system {
    height: 20rem;
    margin: -1rem 0 -1.75rem;
    padding: 0;
  }

  .system input {
    width: 100%;
    height: 100%;
    border: none;
    outline: none;
    background: none;
    color: transparent;
  }

  .system input::placeholder {
    color: transparent;
  }

  /* the system's bar would stay over what covers the page: the title opened, the player, a menu */
  :global(:is(.level[hidden], .stage[hidden], :root:has(dialog[open]))) .system input {
    display: none;
  }

  .system ~ .found {
    padding-top: var(--s24);
  }

  .field-row {
    display: flex;
    align-items: center;
    gap: 1.25rem;
    height: 5.75rem;
    padding: 0 0.6875rem 0 2rem;
    border-radius: var(--radius-pill);
  }

  .field-row:focus-within {
    outline: var(--focus-ring) solid var(--white);
  }

  .search-screen {
    --icon: 2rem;
  }

  .field-row > :global(svg) {
    color: var(--text-muted);
  }

  .query {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: none;
    outline: none;
    background: none;
    font-family: var(--font-display);
    font-size: 2.125rem;
    font-weight: 600;
    letter-spacing: -0.024em;
    color: var(--white);
    text-overflow: ellipsis;
  }

  .query::placeholder {
    font-weight: 500;
    color: var(--text-muted);
  }

  .clear {
    --icon: 1.75rem;
    display: grid;
    place-items: center;
    width: 4.4rem;
    height: 4.4rem;
    border-radius: 50%;
  }

  .keys {
    display: flex;
    align-items: center;
    gap: var(--s16);
    margin-top: var(--s24);
    outline: none;
  }

  .mod,
  .key {
    display: grid;
    place-items: center;
    height: 3.75rem;
    border-radius: 1rem;
    font-size: 1.375rem;
    font-weight: 550;
  }

  .mod {
    padding: 0 1.25rem;
    background: var(--glass-control);
  }

  .letters {
    flex: 1;
    display: flex;
  }

  .key {
    flex: 1;
    font-size: 2rem;
    color: var(--text-secondary);
  }

  .found {
    padding: var(--s64) var(--gutter);
  }

  .group-head {
    margin: 0 0 var(--s24);
  }

  .grid + .note,
  .grid + .group-head {
    margin-top: var(--s64);
  }

  .grid {
    --poster-w: 100%;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(max(11.75rem, 140px), 1fr));
    gap: var(--s40) var(--s24);
  }

  .chip-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
  }

  /* one line, whose room over and under is the focused chip's */
  .recent {
    flex-wrap: nowrap;
    overflow-x: auto;
    padding: var(--s24) var(--gutter);
    margin-bottom: calc(-1 * var(--s24));
    scroll-padding: 0 var(--gutter);
    scrollbar-width: none;
  }

  .recent .chip {
    flex: none;
  }

  .chip-row + .grid {
    margin-top: var(--s40);
  }

  .chip {
    --icon: 1.25rem;
  }

  .note {
    margin: 0 0 var(--s24);
    font-size: var(--type-body);
    color: var(--text-secondary);
  }

  .error {
    color: var(--error);
  }

  .empty {
    margin: 0 0 var(--s8);
  }

  @media (max-width: 900px) {
    .grid {
      grid-template-columns: repeat(auto-fill, minmax(12rem, 1fr));
      gap: var(--s24);
    }

    .chip {
      min-height: 4.4rem;
    }
  }

  @media (max-width: 600px) {
    .search-screen {
      padding: var(--nav-height) 0 var(--level-foot);
    }

    .field-row {
      height: 5.8rem;
      gap: 1rem;
      padding-left: 1.75rem;
    }

    .query {
      font-size: 1.7rem;
    }

    .found {
      padding: var(--s40) var(--gutter);
    }

    .grid {
      grid-template-columns: repeat(auto-fill, minmax(9.5rem, 1fr));
      gap: 1rem;
    }
  }
</style>
