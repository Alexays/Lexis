<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatDuration, formatEndsAt, formatTonightReason } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    Duel,
    EveningState,
    Guest,
    Lang,
    LaunchSurface,
    TitleItem,
    TonightCard,
    TonightRole,
    TonightTrio,
  } from '../lib/types.ts';
  import PosterCard from '../components/PosterCard.svelte';

  interface Props {
    lang: Lang;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    onPlay: (titleId: number, fileId?: number, surface?: LaunchSurface) => void;
  }

  let { lang, onOpenTitle, onPlay }: Props = $props();

  const MOODS = ['light', 'gripping', 'moving', 'chills', 'escape', 'mind', 'cosy'] as const;

  let mode = $state<'trio' | 'duel' | 'duo'>('trio');
  let trio = $state<TonightTrio | null>(null);
  let evening = $state<EveningState | null>(null);
  let loading = $state(true);

  // This or That duel state
  let duel = $state<Duel | null>(null);
  let duelExcluded = $state<number[]>([]);

  // Duo mode state
  let guests = $state<Guest[]>([]);
  let activeGuestId = $state<number | null>(null);
  let newGuestName = $state('');
  let duoDeck = $state<TitleItem[]>([]);
  let duoIdx = $state(0);
  let duoLiked = $state<number[]>([]);
  let duoDisliked = $state<number[]>([]);
  let duoRanked = $state<TitleItem[] | null>(null);

  async function loadTonight() {
    loading = true;
    try {
      const res = await api.tonight();
      trio = res.trio;
      evening = res.evening;
    } catch {
      trio = null;
    } finally {
      loading = false;
    }
  }

  async function updateEvening(patch: Partial<EveningState>) {
    const next = {
      together: patch.together ?? evening?.together ?? false,
      window_minutes:
        patch.window_minutes !== undefined ? patch.window_minutes : (evening?.window_minutes ?? null),
      mood: patch.mood !== undefined ? patch.mood : (evening?.mood ?? null),
      guest_id: patch.guest_id !== undefined ? patch.guest_id : (evening?.guest_id ?? null),
    };
    try {
      const res = await api.setEvening(next);
      trio = res.trio;
      evening = res.evening;
    } catch {
      // Ignore
    }
  }

  async function deferCard(card: TonightCard) {
    try {
      const res = await api.deferTonight(card.item.id);
      trio = res.trio;
    } catch {
      // Ignore
    }
  }

  async function loadDuel(exclude: number[] = []) {
    try {
      const res = await api.tonightDuel(exclude);
      duel = res.duel;
    } catch {
      duel = null;
    }
  }

  async function pickDuel(winner: TonightCard, loser: TonightCard) {
    try {
      await api.tonightChoose(winner.item.id, loser.item.id);
    } catch {
      // Ignore
    }
    const nextExclude = [...duelExcluded, winner.item.id, loser.item.id];
    duelExcluded = nextExclude;
    await loadDuel(nextExclude);
  }

  async function loadDuo(guestId: number | null = activeGuestId) {
    try {
      const res = await api.duo(guestId);
      guests = res.guests;
      duoDeck = res.deck;
      duoIdx = 0;
      duoLiked = [];
      duoDisliked = [];
      duoRanked = null;
    } catch {
      duoDeck = [];
    }
  }

  async function addGuest(e: Event) {
    e.preventDefault();
    const trimmed = newGuestName.trim();
    if (!trimmed) return;
    try {
      const g = await api.duoAddGuest(trimmed);
      guests = [...guests, g];
      activeGuestId = g.id;
      newGuestName = '';
      await loadDuo(g.id);
    } catch {
      // Ignore
    }
  }

  async function removeGuest(id: number) {
    try {
      await api.duoRemoveGuest(id);
      guests = guests.filter((g) => g.id !== id);
      if (activeGuestId === id) {
        activeGuestId = null;
      }
      await loadDuo(activeGuestId);
    } catch {
      // Ignore
    }
  }

  async function voteDuo(liked: boolean) {
    const item = duoDeck[duoIdx];
    if (!item) return;
    const nextLiked = liked ? [...duoLiked, item.id] : duoLiked;
    const nextDisliked = liked ? duoDisliked : [...duoDisliked, item.id];
    duoLiked = nextLiked;
    duoDisliked = nextDisliked;
    void api.duoVote(item.id, liked, activeGuestId).catch(() => {});

    const nextIdx = duoIdx + 1;
    if (nextIdx >= Math.min(duoDeck.length, 8)) {
      try {
        const res = await api.duoRank(nextLiked, nextDisliked, activeGuestId);
        duoRanked = res.items;
      } catch {
        duoRanked = [];
      }
    } else {
      duoIdx = nextIdx;
    }
  }

  function roleLabel(role: TonightRole): string {
    if (role === 'safe_bet') return translate(lang, 'tonight.safeBet');
    if (role === 'familiar') return translate(lang, 'tonight.familiar');
    return translate(lang, 'tonight.gamble');
  }

  function roleSurface(role: TonightRole): LaunchSurface {
    if (role === 'safe_bet') return { surface: 'tonight_safe' };
    if (role === 'familiar') return { surface: 'tonight_familiar' };
    return { surface: 'tonight_gamble' };
  }

  function switchMode(next: 'trio' | 'duel' | 'duo') {
    mode = next;
    if (next === 'duel' && !duel) void loadDuel(duelExcluded);
    if (next === 'duo' && duoDeck.length === 0) void loadDuo(activeGuestId);
  }

  $effect(() => {
    void loadTonight();
  });
</script>

<div class="tonight-screen">
  <header class="page-head">
    <div>
      <span class="t-label">
        {trio?.afternoon ? translate(lang, 'tonight.afternoon') : translate(lang, 'tonight.title')}
      </span>
      <h1 class="t-title">
        {trio?.afternoon ? translate(lang, 'tonight.afternoon') : translate(lang, 'tonight.title')}
      </h1>
    </div>

    <div class="mode-tabs">
      <button type="button" class="chip" class:active={mode === 'trio'} onclick={() => switchMode('trio')}>
        {translate(lang, 'tonight.title')}
      </button>
      <button type="button" class="chip" class:active={mode === 'duel'} onclick={() => switchMode('duel')}>
        {translate(lang, 'tonight.duel')}
      </button>
      <button type="button" class="chip" class:active={mode === 'duo'} onclick={() => switchMode('duo')}>
        {translate(lang, 'tonight.duo')}
      </button>
    </div>
  </header>

  {#if mode === 'trio'}
    <!-- Evening preferences controls -->
    <div class="controls-bar glass-panel">
      <div class="control-group">
        <button
          type="button"
          class="chip"
          class:active={!evening?.together}
          onclick={() => updateEvening({ together: false })}
        >
          {translate(lang, 'tonight.solo')}
        </button>
        <button
          type="button"
          class="chip"
          class:active={!!evening?.together}
          onclick={() => updateEvening({ together: true })}
        >
          {translate(lang, 'tonight.together')}
        </button>
      </div>

      <div class="control-group">
        <button
          type="button"
          class="chip"
          class:active={evening?.window_minutes == null}
          onclick={() => updateEvening({ window_minutes: null })}
        >
          {translate(lang, 'tonight.anyTime')}
        </button>
        <button
          type="button"
          class="chip"
          class:active={evening?.window_minutes === 95}
          onclick={() => updateEvening({ window_minutes: 95 })}
        >
          {translate(lang, 'tonight.shortWindow')}
        </button>
        <button
          type="button"
          class="chip"
          class:active={evening?.window_minutes === 125}
          onclick={() => updateEvening({ window_minutes: 125 })}
        >
          {translate(lang, 'tonight.twoHours')}
        </button>
      </div>

      <div class="control-group moods">
        {#each MOODS as m (m)}
          <button
            type="button"
            class="chip"
            class:active={evening?.mood === m}
            onclick={() => updateEvening({ mood: evening?.mood === m ? null : m })}
          >
            {translate(lang, `mood.${m}`)}
          </button>
        {/each}
      </div>
    </div>

    {#if loading}
      <p class="t-label">{translate(lang, 'common.loading')}</p>
    {:else if !trio || (trio.cards.length === 0 && trio.gaps.length === 0)}
      <div class="empty-box glass-panel">
        <p>{translate(lang, 'common.empty')}</p>
      </div>
    {:else}
      <div class="trio-grid">
        {#each trio.cards as card (card.item.id)}
          {@const reason = formatTonightReason(card, lang)}
          {@const dur = formatDuration(card.runtime_secs, lang)}
          {@const ends = formatEndsAt(card.runtime_secs, lang)}
          <article class="trio-card glass-panel">
            <div class="trio-art">
              <img
                src={api.artworkUrl('backdrop', card.item.id)}
                alt={card.item.name}
                onerror={(e) => {
                  const img = e.currentTarget as HTMLImageElement;
                  if (!img.dataset.triedPoster) {
                    img.dataset.triedPoster = '1';
                    img.src = api.artworkUrl('poster', card.item.id);
                  } else {
                    img.style.display = 'none';
                  }
                }}
              />
              <div class="trio-scrim"></div>
              <span class="role-pill">{roleLabel(card.role)}</span>
            </div>

            <div class="trio-body">
              <h2 class="t-headline">{card.item.name}</h2>
              <div class="trio-meta t-tabular">
                {#if card.item.year}<span>{card.item.year}</span>{/if}
                {#if dur}<span>{dur}</span>{/if}
                {#if ends}<span>{ends}</span>{/if}
              </div>
              {#if reason}
                <p class="trio-reason">{reason}</p>
              {/if}

              <div class="trio-actions">
                <button
                  type="button"
                  class="btn btn-primary btn-sm"
                  onclick={() =>
                    onPlay(
                      card.item.id,
                      card.resume_file_id ?? undefined,
                      roleSurface(card.role),
                    )}
                >
                  ▶ {card.resume_file_id ? translate(lang, 'tonight.carryOn') : translate(lang, 'home.play')}
                </button>
                <button
                  type="button"
                  class="btn btn-sm"
                  onclick={() => onOpenTitle(card.item.id, roleSurface(card.role))}
                >
                  {translate(lang, 'tonight.details')}
                </button>
                {#if trio.passes_left > 0}
                  <button
                    type="button"
                    class="chip"
                    onclick={() => deferCard(card)}
                  >
                    {translate(lang, 'tonight.notTonightLeft', { count: trio.passes_left })}
                  </button>
                {/if}
              </div>
            </div>
          </article>
        {/each}

        {#each trio.gaps as gap (gap.role)}
          <article class="trio-card trio-gap glass-panel">
            <span class="t-label">{roleLabel(gap.role)}</span>
            <p class="trio-reason">
              {translate(
                lang,
                gap.reason === 'no_time' ? 'tonight.gapNoTime' : 'tonight.gapExhausted',
              )}
            </p>
          </article>
        {/each}
      </div>

      {#if trio.more.length > 0}
        <section class="more-section">
          <h2 class="t-row-title">{translate(lang, 'tonight.more')}</h2>
          <div class="more-rail">
            {#each trio.more as item (item.id)}
              <PosterCard
                {item}
                {lang}
                onOpen={() => onOpenTitle(item.id, { surface: 'tonight_more' })}
              />
            {/each}
          </div>
        </section>
      {/if}
    {/if}
  {:else if mode === 'duel'}
    <section class="duel-section">
      <div class="duel-head">
        <p class="duel-prompt">{translate(lang, 'tonight.duelPrompt')}</p>
        <button
          type="button"
          class="btn btn-sm"
          onclick={() => {
            if (duel) {
              duelExcluded = [...duelExcluded, duel.left.item.id, duel.right.item.id];
            }
            void loadDuel(duelExcluded);
          }}
        >
          {translate(lang, 'tonight.duelSkip')}
        </button>
      </div>

      {#if !duel}
        <div class="empty-box glass-panel">
          <p>{translate(lang, 'common.empty')}</p>
        </div>
      {:else}
        <div class="duel-pair">
          {#each [
            { card: duel.left, other: duel.right },
            { card: duel.right, other: duel.left },
          ] as pair (pair.card.item.id)}
            <div class="duel-card glass-panel">
              <div class="trio-art">
                <img
                  src={api.artworkUrl('backdrop', pair.card.item.id)}
                  alt={pair.card.item.name}
                  onerror={(e) => {
                    (e.currentTarget as HTMLImageElement).style.display = 'none';
                  }}
                />
                <div class="trio-scrim"></div>
              </div>
              <div class="trio-body">
                <h2 class="t-headline">{pair.card.item.name}</h2>
                <p class="trio-reason">{formatTonightReason(pair.card, lang)}</p>
                <div class="trio-actions">
                  <button
                    type="button"
                    class="btn btn-primary"
                    onclick={() => pickDuel(pair.card, pair.other)}
                  >
                    {pair.card.item.name}
                  </button>
                  <button
                    type="button"
                    class="btn"
                    onclick={() => onPlay(pair.card.item.id, undefined, { surface: 'this_or_that' })}
                  >
                    ▶ {translate(lang, 'home.play')}
                  </button>
                </div>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {:else}
    <!-- Duo watch-together mode -->
    <section class="duo-section">
      <div class="duo-guests glass-panel">
        <span class="t-label">{translate(lang, 'tonight.guests')}</span>
        <div class="guest-row">
          <button
            type="button"
            class="chip"
            class:active={activeGuestId === null}
            onclick={() => {
              activeGuestId = null;
              void loadDuo(null);
            }}
          >
            {translate(lang, 'tonight.together')}
          </button>
          {#each guests as g (g.id)}
            <div class="guest-chip">
              <button
                type="button"
                class="chip"
                class:active={activeGuestId === g.id}
                onclick={() => {
                  activeGuestId = g.id;
                  void loadDuo(g.id);
                }}
              >
                {g.name}
              </button>
              <button
                type="button"
                class="guest-rm"
                aria-label="Remove"
                onclick={() => removeGuest(g.id)}
              >
                ×
              </button>
            </div>
          {/each}
          <form class="guest-form" onsubmit={addGuest}>
            <input
              class="field guest-input"
              type="text"
              bind:value={newGuestName}
              placeholder={translate(lang, 'tonight.guestPlaceholder')}
            />
            <button type="submit" class="btn btn-sm">{translate(lang, 'settings.add')}</button>
          </form>
        </div>
      </div>

      {#if duoRanked}
        <div class="duo-results">
          <div class="duel-head">
            <h2 class="t-row-title">{translate(lang, 'tonight.duoResults')}</h2>
            <button type="button" class="btn btn-sm" onclick={() => loadDuo(activeGuestId)}>
              {translate(lang, 'tonight.duoReset')}
            </button>
          </div>
          {#if duoRanked.length === 0}
            <p class="trio-reason">{translate(lang, 'common.empty')}</p>
          {:else}
            <div class="more-rail">
              {#each duoRanked as item (item.id)}
                <PosterCard
                  {item}
                  {lang}
                  onOpen={() => onOpenTitle(item.id, { surface: 'duo' })}
                />
              {/each}
            </div>
          {/if}
        </div>
      {:else if duoDeck[duoIdx]}
        {@const current = duoDeck[duoIdx]}
        <div class="duo-card glass-panel">
          <div class="duo-poster">
            <PosterCard
              item={current}
              {lang}
              onOpen={() => onOpenTitle(current.id, { surface: 'duo' })}
            />
          </div>
          <div class="duo-card-body">
            <span class="t-label t-tabular">
              {duoIdx + 1} / {Math.min(duoDeck.length, 8)}
            </span>
            <h2 class="t-title">{current.name}</h2>
            <p class="trio-reason">{translate(lang, 'tonight.duoHint')}</p>
            <div class="trio-actions">
              <button type="button" class="btn btn-primary" onclick={() => voteDuo(true)}>
                ✓ {translate(lang, 'tonight.duoLike')}
              </button>
              <button type="button" class="btn" onclick={() => voteDuo(false)}>
                ✕ {translate(lang, 'tonight.duoPass')}
              </button>
            </div>
          </div>
        </div>
      {:else}
        <div class="empty-box glass-panel">
          <p>{translate(lang, 'common.empty')}</p>
        </div>
      {/if}
    </section>
  {/if}
</div>

<style>
  .tonight-screen {
    padding: calc(var(--nav-height) + var(--s24)) var(--gutter) var(--s64);
    display: flex;
    flex-direction: column;
    gap: var(--s24);
  }

  .page-head {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: var(--s16);
  }

  .page-head h1 {
    margin: 4px 0 0;
  }

  .mode-tabs {
    display: flex;
    gap: 8px;
  }

  .controls-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s16);
    padding: 14px 18px;
  }

  .control-group {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .moods {
    padding-left: 8px;
    border-left: 1px solid var(--glass-rule);
  }

  .trio-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: var(--s24);
  }

  .trio-card {
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .trio-gap {
    padding: var(--s24);
    justify-content: center;
    gap: var(--s8);
    min-height: 220px;
  }

  .trio-art {
    position: relative;
    aspect-ratio: 16 / 9;
    background: linear-gradient(155deg, #1b1929 0%, var(--bg-1) 100%);
    overflow: hidden;
  }

  .trio-art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .trio-scrim {
    position: absolute;
    inset: 0;
    background: linear-gradient(to top, rgba(16, 16, 20, 0.92), transparent 65%);
  }

  .role-pill {
    position: absolute;
    top: 12px;
    left: 12px;
    padding: 5px 11px;
    border-radius: var(--radius-pill);
    background: rgba(11, 11, 15, 0.72);
    border: 1px solid rgba(244, 241, 250, 0.16);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--accent);
  }

  .trio-body {
    padding: 18px 20px 20px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    flex: 1;
  }

  .trio-body h2 {
    margin: 0;
  }

  .trio-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    font-size: 13px;
    color: var(--text-muted);
  }

  .trio-reason {
    margin: 0;
    color: var(--text-secondary);
    font-size: 14px;
  }

  .trio-actions {
    margin-top: auto;
    padding-top: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .more-section {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .more-section h2 {
    margin: 0;
  }

  .more-rail {
    display: flex;
    gap: var(--s16);
    overflow-x: auto;
    padding: 10px 4px;
  }

  .duel-section,
  .duo-section {
    display: flex;
    flex-direction: column;
    gap: var(--s24);
  }

  .duel-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s16);
  }

  .duel-prompt {
    margin: 0;
    color: var(--text-secondary);
    font-size: 16px;
  }

  .duel-pair {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(340px, 1fr));
    gap: var(--s24);
  }

  .duel-card {
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .duo-guests {
    padding: 16px 20px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .guest-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  .guest-chip {
    display: inline-flex;
    align-items: center;
    gap: 2px;
  }

  .guest-rm {
    width: 24px;
    height: 24px;
    border-radius: 50%;
    color: var(--text-muted);
    font-size: 16px;
  }

  .guest-rm:hover {
    color: var(--error);
  }

  .guest-form {
    display: flex;
    gap: 8px;
    align-items: center;
  }

  .guest-input {
    width: 180px;
    padding: 7px 12px;
  }

  .duo-card {
    padding: var(--s24);
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s40);
    max-width: 760px;
  }

  .duo-card-body {
    flex: 1;
    min-width: 260px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .duo-card-body h2 {
    margin: 0;
  }

  .empty-box {
    padding: var(--s40);
    text-align: center;
    color: var(--text-secondary);
  }
</style>
