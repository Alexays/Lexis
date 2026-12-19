<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatDuration, formatSearchReason } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    AskFilters,
    AskResult,
    Lang,
    LaunchSurface,
    SearchResults,
  } from '../lib/types.ts';
  import PosterCard from '../components/PosterCard.svelte';

  interface Props {
    lang: Lang;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
  }

  let { lang, onOpenTitle }: Props = $props();

  let mode = $state<'search' | 'ask'>('search');
  let query = $state('');
  let loading = $state(false);
  let searchResults = $state<SearchResults | null>(null);
  let askResult = $state<AskResult | null>(null);
  let searchSeq = 0;

  const ASK_CHIPS_EN = [
    'Unseen film under 100 min',
    'Gripping 90s thriller',
    'Light comedy for tonight',
    'Comforting rewatch',
    'Sci-fi series',
  ];

  const ASK_CHIPS_FR = [
    'Film non vu de moins de 100 min',
    'Thriller haletant des années 90',
    'Comédie légère pour ce soir',
    'Déjà vu réconfortant',
    'Série science-fiction',
  ];

  let askChips = $derived(lang === 'fr' ? ASK_CHIPS_FR : ASK_CHIPS_EN);

  async function runSearch(q: string) {
    const trimmed = q.trim();
    if (!trimmed) {
      searchResults = null;
      return;
    }
    const seq = ++searchSeq;
    loading = true;
    try {
      const res = await api.search(trimmed);
      if (seq === searchSeq) {
        searchResults = res;
      }
    } catch {
      if (seq === searchSeq) searchResults = { hits: [], relaxed: false };
    } finally {
      if (seq === searchSeq) loading = false;
    }
  }

  async function runAsk(q: string) {
    const trimmed = q.trim();
    if (!trimmed) return;
    const seq = ++searchSeq;
    loading = true;
    try {
      const res = await api.ask(trimmed);
      if (seq === searchSeq) {
        askResult = res;
      }
    } catch {
      if (seq === searchSeq) askResult = null;
    } finally {
      if (seq === searchSeq) loading = false;
    }
  }

  async function updateAskFilters(next: AskFilters) {
    const seq = ++searchSeq;
    loading = true;
    try {
      const res = await api.askWith(next);
      if (seq === searchSeq) askResult = res;
    } catch {
      // Ignore
    } finally {
      if (seq === searchSeq) loading = false;
    }
  }

  function handleInput() {
    if (mode === 'search') {
      void runSearch(query);
    }
  }

  function handleSubmit(e: Event) {
    e.preventDefault();
    if (mode === 'ask') {
      void runAsk(query);
    } else {
      void runSearch(query);
    }
  }

  function pickIdea(text: string) {
    mode = 'ask';
    query = text;
    void runAsk(text);
  }

  interface FilterChip {
    id: string;
    label: string;
    remove: () => AskFilters;
  }

  let parsedChips = $derived.by((): FilterChip[] => {
    const f = askResult?.filters;
    if (!f) return [];
    const list: FilterChip[] = [];
    if (f.kind) {
      list.push({
        id: 'kind',
        label: translate(lang, f.kind === 'movie' ? 'ask.movies' : 'ask.shows'),
        remove: () => ({ ...f, kind: null }),
      });
    }
    if (f.max_minutes != null) {
      list.push({
        id: 'max_minutes',
        label: translate(lang, 'ask.length', { time: formatDuration(f.max_minutes * 60, lang) }),
        remove: () => ({ ...f, max_minutes: null }),
      });
    }
    if (f.unseen) {
      list.push({
        id: 'unseen',
        label: translate(lang, 'ask.unseen'),
        remove: () => ({ ...f, unseen: false }),
      });
    }
    if (f.rewatch) {
      list.push({
        id: 'rewatch',
        label: translate(lang, 'ask.rewatch'),
        remove: () => ({ ...f, rewatch: false }),
      });
    }
    if (f.tonight) {
      list.push({
        id: 'tonight',
        label: translate(lang, 'ask.tonight'),
        remove: () => ({ ...f, tonight: false }),
      });
    }
    if (f.decade != null) {
      list.push({
        id: 'decade',
        label: translate(lang, 'ask.decade', { decade: f.decade }),
        remove: () => ({ ...f, decade: null }),
      });
    }
    if (f.mood) {
      list.push({
        id: 'mood',
        label: translate(lang, `mood.${f.mood}`),
        remove: () => ({ ...f, mood: null }),
      });
    }
    for (const person of f.people) {
      list.push({
        id: `person-${person}`,
        label: translate(lang, 'ask.person', { name: person }),
        remove: () => ({ ...f, people: f.people.filter((p) => p !== person) }),
      });
    }
    if (f.text) {
      list.push({
        id: 'text',
        label: translate(lang, 'ask.words', { text: f.text }),
        remove: () => ({ ...f, text: '' }),
      });
    }
    return list;
  });
</script>

<div class="search-screen">
  <header class="search-head">
    <div class="mode-switch">
      <button
        type="button"
        class="chip"
        class:active={mode === 'search'}
        onclick={() => {
          mode = 'search';
          if (query.trim()) void runSearch(query);
        }}
      >
        {translate(lang, 'search.modeSearch')}
      </button>
      <button
        type="button"
        class="chip"
        class:active={mode === 'ask'}
        onclick={() => {
          mode = 'ask';
          if (query.trim()) void runAsk(query);
        }}
      >
        {translate(lang, 'search.modeAsk')}
      </button>
    </div>

    <form class="search-form" onsubmit={handleSubmit}>
      <input
        class="field search-input"
        type="search"
        bind:value={query}
        oninput={handleInput}
        placeholder={translate(
          lang,
          mode === 'ask' ? 'search.askPlaceholder' : 'search.placeholder',
        )}
      />
      {#if mode === 'ask'}
        <button type="submit" class="btn btn-primary">
          {translate(lang, 'search.askButton')}
        </button>
      {/if}
    </form>
  </header>

  {#if mode === 'ask'}
    <div class="ideas">
      <span class="t-label">{translate(lang, 'search.askIdeas')}</span>
      <div class="chip-row">
        {#each askChips as idea (idea)}
          <button type="button" class="chip" onclick={() => pickIdea(idea)}>
            {idea}
          </button>
        {/each}
      </div>
    </div>

    {#if parsedChips.length > 0}
      <div class="chip-row">
        {#each parsedChips as c (c.id)}
          <button
            type="button"
            class="chip active"
            onclick={() => updateAskFilters(c.remove())}
          >
            {c.label} ×
          </button>
        {/each}
      </div>
    {/if}

    {#if loading}
      <p class="t-label">{translate(lang, 'common.loading')}</p>
    {:else if askResult}
      {#if askResult.items.length === 0}
        <p class="hint">{translate(lang, 'search.empty', { query })}</p>
      {:else}
        <div class="grid">
          {#each askResult.items as item (item.id)}
            <PosterCard
              {item}
              {lang}
              onOpen={() => onOpenTitle(item.id, { surface: 'ask' })}
            />
          {/each}
        </div>
      {/if}
    {/if}
  {:else}
    {#if !query.trim()}
      <p class="hint">{translate(lang, 'search.hint')}</p>
      <div class="ideas">
        <span class="t-label">{translate(lang, 'search.askIdeas')}</span>
        <div class="chip-row">
          {#each askChips as idea (idea)}
            <button type="button" class="chip" onclick={() => pickIdea(idea)}>
              {idea}
            </button>
          {/each}
        </div>
      </div>
    {:else if loading && !searchResults}
      <p class="t-label">{translate(lang, 'common.loading')}</p>
    {:else if searchResults}
      {#if searchResults.relaxed && searchResults.hits.length > 0}
        <p class="hint">{translate(lang, 'search.relaxed', { query })}</p>
      {/if}
      {#if searchResults.hits.length === 0}
        <p class="hint">{translate(lang, 'search.empty', { query })}</p>
      {:else}
        <div class="grid">
          {#each searchResults.hits as hit (hit.item.id)}
            {@const reason = formatSearchReason(hit.reason, lang)}
            <PosterCard
              item={hit.item}
              {lang}
              subtitle={reason || (hit.item.year ? String(hit.item.year) : '')}
              onOpen={() => onOpenTitle(hit.item.id, { surface: 'search' })}
            />
          {/each}
        </div>
      {/if}
    {/if}
  {/if}
</div>

<style>
  .search-screen {
    padding: calc(var(--nav-height) + var(--s24)) var(--gutter) var(--s64);
    display: flex;
    flex-direction: column;
    gap: var(--s24);
  }

  .search-head {
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 820px;
  }

  .mode-switch {
    display: flex;
    gap: 8px;
  }

  .search-form {
    display: flex;
    gap: 12px;
  }

  .search-input {
    font-size: 16px;
    padding: 13px 16px;
  }

  .ideas {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .chip-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .hint {
    margin: 0;
    color: var(--text-secondary);
    font-size: 15px;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--poster-w), 1fr));
    gap: var(--s24) var(--s16);
    justify-items: start;
  }
</style>
