<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { formatDuration, formatEpisodeCode } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { AskFilters, AskResult, Lang, LaunchSurface, QueueItem, SearchHit, SearchResults } from '../lib/types.ts';

  import PosterCard from '../components/PosterCard.svelte';

  interface Props {
    lang: Lang;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
  }

  let { lang, onOpenTitle }: Props = $props();

  const LETTERS = 'abcdefghijklmnopqrstuvwxyz'.split('');
  const SYMBOLS = "1234567890-'&.,:!?".split('');
  // stored as the tvOS app writes them: joined by newline, percent-encoded
  const RECENT_KEY = 'search.recent.v1';
  const ASK_CHIPS = {
    en: ['Unseen film under 100 min', 'Gripping 90s thriller', 'Light comedy for tonight', 'Comforting rewatch', 'Sci-fi series'],
    fr: [
      'Film non vu de moins de 100 min',
      'Thriller haletant des années 90',
      'Comédie légère pour ce soir',
      'Déjà vu réconfortant',
      'Série science-fiction',
    ],
  };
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
  /** The query the results on screen belong to, not the one being typed. */
  let ran = $state('');
  let results = $state<SearchResults | null>(null);
  let error = $state('');
  let pending = $state(false);
  let ask = $state<AskResult | null>(null);
  let askPending = $state(false);
  let queue = $state<QueueItem[]>([]);
  let recent = $state<string[]>(loadRecent());
  // a recent query was picked: the focus goes to the first card it finds
  let picked = false;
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

  api
    .queue()
    .then((read) => (queue = read.queue))
    .catch(() => {});

  // One search per pause in the typing and a longer one for the same words read as a wish.
  $effect(() => {
    const typed = query.trim();
    keepable = false;
    if (typed.length < 2) {
      results = null;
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
    let found: SearchResults | null = null;
    let failed = '';
    try {
      found = await api.search(typed, 60);
    } catch (e) {
      failed = e instanceof Error ? e.message : String(e);
    }
    if (typed !== query.trim()) return;
    results = found;
    error = failed;
    keepable = !!found && found.hits.length > 0 && !found.relaxed;
    ran = typed;
    pending = false;
    if (picked) {
      picked = false;
      await tick();
      document.querySelector<HTMLElement>('.found .card')?.focus();
    }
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

  function open(id: number, surface: 'search' | 'ask' | 'queue') {
    remember();
    onOpenTitle(id, { surface });
  }

  let groups = $derived.by(() => {
    const out: { kind: SearchHit['reason']['kind']; values: Set<string>; hits: SearchHit[] }[] = [];
    for (const hit of results?.hits ?? []) {
      const r = hit.reason;
      const value =
        r.kind === 'cast' || r.kind === 'director' || r.kind === 'crew'
          ? r.who
          : r.kind === 'genre'
            ? r.what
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

  let asked = $derived(ran !== '');
  let ideas = $derived(ask?.items.slice(0, 16) ?? []);
</script>

<div class="search-screen">
  <div class="entry">
    <label class="field-row">
      <svg viewBox="0 0 26 26" aria-hidden="true"><circle cx="11" cy="11" r="8" /><path d="M17 17l7 7" /></svg>
      <!-- out of the arrows' reach: the remote types on the keys below, a keyboard types anywhere here -->
      <input
        class="query"
        type="text"
        tabindex="-1"
        enterkeyhint="search"
        spellcheck="false"
        autocomplete="off"
        bind:value={query}
        placeholder={translate(lang, 'search.placeholder')}
        aria-label={translate(lang, 'nav.search')}
      />
    </label>
    <div class="keys" role="toolbar" tabindex="-1" aria-label={translate(lang, 'search.keyboard')} onkeydown={onKeysDown}>
      <button type="button" class="mod" onclick={() => (symbols = !symbols)}>{symbols ? 'abc' : '123'}</button>
      <button type="button" class="mod" onclick={() => type(' ')}>{translate(lang, 'search.space')}</button>
      <div class="letters">
        {#each symbols ? SYMBOLS : LETTERS as k (k)}
          <button type="button" class="key" onclick={() => type(k)}>{k}</button>
        {/each}
      </div>
      <button type="button" class="key erase" aria-label={translate(lang, 'search.erase')} onclick={() => (query = query.slice(0, -1))}>
        <svg viewBox="0 0 42 32" aria-hidden="true"
          ><path d="M13 2h25a4 4 0 014 4v20a4 4 0 01-4 4H13L0 16z" /><path class="x" d="M20 10l12 12M32 10L20 22" /></svg
        >
      </button>
    </div>
  </div>

  <div class="found">
    {#if pending && !results}
      <p class="note">{translate(lang, 'search.pending')}</p>
    {/if}
    {#if error}
      <p class="note error">{error}</p>
      <button type="button" class="btn" onclick={() => void search(query.trim())}>{translate(lang, 'common.retry')}</button>
    {:else if results?.hits.length || ideas.length}
      {#if results?.relaxed}
        <p class="note">{translate(lang, 'search.relaxed', { query: ran })}</p>
      {/if}
      {#each groups as g (g.kind)}
        <h2 class="t-label group-head">{g.heading}</h2>
        <div class="grid" data-focus-section>
          {#each g.hits as hit (hit.item.id)}
            <PosterCard item={hit.item} {lang} onOpen={() => open(hit.item.id, 'search')} />
          {/each}
        </div>
      {/each}
      {#if ideas.length}
        <h2 class="t-label group-head">{translate(lang, 'search.ideas')}</h2>
        {#if chips.length}
          <div class="chip-row" data-focus-section>
            {#each chips as c (c.label)}
              <button
                type="button"
                class="chip active"
                aria-label={translate(lang, 'search.askRemove', { filter: c.label })}
                onclick={() => void runAsk(() => api.askWith(c.without), query.trim())}>{c.label}</button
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
    {:else}
      {#if asked && !askPending}
        <h2 class="t-title empty">{translate(lang, 'search.empty', { query: ran })}</h2>
        <p class="hint">{translate(lang, 'search.hint')}</p>
      {/if}
      {#if !asked}
        {#if recent.length}
          <h2 class="t-label group-head">{translate(lang, 'search.recent')}</h2>
          <div class="chip-row" data-focus-section>
            {#each recent as r (r)}
              <button
                type="button"
                class="chip"
                onclick={() => {
                  picked = true;
                  query = r;
                }}>{r}</button
              >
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
        <h2 class="t-label group-head">{translate(lang, 'search.askIdeas')}</h2>
        <div class="chip-row" data-focus-section>
          {#each ASK_CHIPS[lang] as idea (idea)}
            <button type="button" class="chip" onclick={() => (query = idea)}>{idea}</button>
          {/each}
        </div>
        {#if queue.length}
          <h2 class="t-row-title group-head">{translate(lang, 'row.upNext')}</h2>
          <div class="rail" data-focus-section>
            {#each queue as q (q.item.id)}
              <PosterCard
                item={q.item}
                {lang}
                landscape={true}
                progress={q.duration_secs > 0 ? q.position_secs / q.duration_secs : 0}
                subtitle={formatEpisodeCode(q.season, q.episode, lang)}
                onOpen={() => open(q.item.id, 'queue')}
              />
            {/each}
          </div>
        {/if}
      {/if}
    {/if}
  </div>
</div>

<style>
  .search-screen {
    padding-top: var(--nav-height);
  }

  /* the system search band: the field, the keyboard, a hairline under them */
  .entry {
    padding: var(--s24) var(--gutter) var(--s40);
    border-bottom: 1px solid var(--hairline);
  }

  .field-row {
    display: flex;
    align-items: center;
    gap: 38px;
    height: 70px;
    padding-left: 22px;
  }

  .field-row svg {
    flex: none;
    width: 56px;
    height: 56px;
    fill: none;
    stroke: var(--text-muted);
    stroke-width: 3.4;
    stroke-linecap: round;
  }

  .query {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: none;
    outline: none;
    background: none;
    font-family: var(--font-display);
    font-size: 58px;
    font-weight: 700;
    letter-spacing: -0.5px;
    color: var(--white);
    text-overflow: ellipsis;
  }

  .query::placeholder {
    color: #55555c;
  }

  .keys {
    display: flex;
    align-items: center;
    gap: 30px;
    margin-top: 28px;
    padding: 0 8px 0 72px;
    outline: none;
  }

  .mod {
    height: 38px;
    padding: 0 13px;
    border-radius: 6px;
    background: var(--text-muted);
    color: var(--on-white);
    font-size: var(--type-label);
    text-transform: uppercase;
    transition: transform var(--dur-focus) ease-out, background-color var(--dur-focus) ease-out;
  }

  .mod:hover,
  .mod:focus-visible {
    outline: none;
    background: var(--white);
    transform: scale(1.2);
  }

  .letters {
    flex: 1;
    display: flex;
    justify-content: space-between;
  }

  .key {
    position: relative;
    isolation: isolate;
    width: 54px;
    height: 76px;
    font-size: 46px;
    color: var(--text-secondary);
  }

  /* the focused key's tile is wider than its slot, as the system's */
  .key::before {
    content: '';
    position: absolute;
    inset: 0 -6px;
    z-index: -1;
    border-radius: 16px;
    background: var(--white);
    opacity: 0;
    transition: opacity var(--dur-focus) ease-out;
  }

  .key:hover,
  .key:focus-visible {
    outline: none;
    color: var(--on-white);
  }

  .key:hover::before,
  .key:focus-visible::before {
    opacity: 1;
  }

  .erase svg {
    width: 42px;
    height: 32px;
    vertical-align: middle;
    fill: currentColor;
  }

  .erase .x {
    fill: none;
    stroke: var(--bg-0);
    stroke-width: 4;
    stroke-linecap: round;
  }

  .erase:hover .x,
  .erase:focus-visible .x {
    stroke: var(--white);
  }

  .found {
    padding: var(--s40) var(--gutter) 60px;
  }

  .group-head {
    margin: 0 0 var(--s24);
    color: var(--text);
  }

  .grid + .group-head,
  .chip-row + .group-head,
  .hint + .group-head {
    margin-top: var(--s40);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(8, var(--poster-w));
    gap: var(--s64) var(--s24);
  }

  .chip-row,
  .rail {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s16);
  }

  .chip-row + .grid {
    margin-top: var(--s24);
  }

  .rail {
    flex-wrap: nowrap;
    gap: var(--s24);
  }

  .note,
  .hint {
    margin: 0 0 var(--s16);
    font-size: var(--type-caption);
    color: var(--text-muted);
  }

  .hint {
    font-size: var(--type-body);
    color: var(--text-secondary);
  }

  .error {
    color: var(--error);
  }

  .empty {
    margin: 0 0 var(--s8);
  }
</style>
