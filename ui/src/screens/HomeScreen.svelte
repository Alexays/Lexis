<script module lang="ts">
  import type { HomeResponse } from '../lib/types.ts';

  // Kept over a tab switch, as the tvOS shell keeps its home model: a return finds the rails as they were.
  let kept: HomeResponse | null = null;
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { api } from '../lib/api.ts';
  import { formatDuration, formatEpisodeCode, formatEvidence, formatHomeReason } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    ApiVerdict,
    DetailResponse,
    HomeReason,
    Lang,
    LaunchSurface,
    QueueItem,
    SourcesResponse,
    TitleItem,
  } from '../lib/types.ts';
  import PosterCard from '../components/PosterCard.svelte';
  import PosterRow from '../components/PosterRow.svelte';

  interface Props {
    lang: Lang;
    hasSources: boolean;
    scanning: boolean;
    /** The host's changes count a write answered: a home read before it is read again. */
    changes?: number;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    onPlay: (titleId: number, fileId?: number, surface?: LaunchSurface) => void;
    onOpenRow: (title: string, reason: HomeReason) => void;
    onOpenSettings: () => void;
    onOpenTaste: () => void;
  }

  let {
    lang,
    hasSources,
    scanning,
    changes = 0,
    onOpenTitle,
    onPlay,
    onOpenRow,
    onOpenSettings,
    onOpenTaste,
  }: Props = $props();

  let home = $state<HomeResponse | null>(kept);
  let loading = $state(!kept);
  let error = $state('');
  // The title under the remote, the one its backdrop shows, and its detail once read.
  let heroItem = $state<TitleItem | null>(null);
  let backdropId = $state<number | null>(null);
  let heroDetail = $state<DetailResponse | null>(null);
  let backdropFailed = $state(false);
  // The reason the hero's room is open over: it follows the remote down the screen.
  let lane = $state(0);
  let room = $state<HTMLElement>();

  async function loadHome() {
    loading = true;
    error = '';
    try {
      const data = await api.home();
      if (data.rows.length === 0 && data.queue.length === 0 && data.watchlist.length === 0) {
        const [mLib, sLib] = await Promise.all([
          api.library({ kind: 'movie', sort: 'recently_added', limit: 24 }).catch(() => null),
          api.library({ kind: 'show', sort: 'recently_added', limit: 24 }).catch(() => null),
        ]);
        const fallbackItems = [...(mLib?.items ?? []), ...(sLib?.items ?? [])];
        if (fallbackItems.length > 0) {
          data.rows = [
            {
              reason: { type: 'recently_added' },
              items: fallbackItems,
              more: false,
              places: [],
            },
          ];
        }
      }
      home = kept = data;
      void api.recordHomeOpen().catch(() => {});
      if (!heroItem) {
        const first = firstItem(data);
        if (first) land(first);
      }
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      loading = false;
    }
  }

  const firstItem = (data: HomeResponse) =>
    data.tonight?.cards[0]?.item ?? data.queue[0]?.item ?? data.rows.find((r) => r.items.length > 0)?.items[0] ?? null;

  // A step lands its title at once; a sweep (steps closer than REST) lands once, on the card it ends
  // on, and only then are the backdrop decoded and the detail read.
  const REST = 180;
  let moved = -REST;
  let settling = 0;

  function land(item: TitleItem) {
    heroItem = item;
    backdropId = item.id;
    backdropFailed = false;
    void api
      .detail(item.id)
      .then((d) => {
        if (heroItem?.id === item.id) heroDetail = d;
      })
      .catch(() => {});
  }

  async function openRoom(next: number) {
    lane = next;
    await tick();
    if (room) window.scrollTo({ top: room.getBoundingClientRect().top + window.scrollY - 24, behavior: 'instant' });
  }

  function selectHero(item: TitleItem) {
    const at = document.activeElement?.closest<HTMLElement>('[data-lane]');
    const next = at ? Number(at.dataset.lane) : lane;
    if (next === lane && heroItem?.id === item.id) return;
    clearTimeout(settling);
    const sweeping = performance.now() - moved < REST;
    moved = performance.now();
    if (next !== lane) {
      // the title before the room: the room opening shows it, the backdrop waits for the rest
      heroItem = item;
      void openRoom(next);
    } else if (!sweeping) {
      return land(item);
    }
    settling = window.setTimeout(() => land(item), REST);
  }

  // Back at the bar, the screen is its first one again, with the first title.
  function onFocusIn(e: FocusEvent) {
    if (!(e.target instanceof Element) || !e.target.closest('.bar') || !home || lane === 0) return;
    clearTimeout(settling);
    const first = firstItem(home);
    if (first) land(first);
    lane = 0;
    window.scrollTo({ top: 0, behavior: 'instant' });
  }

  $effect(() => () => clearTimeout(settling));

  async function dismissQueue(q: QueueItem) {
    try {
      await api.dismissResume(q.item.id, true);
      if (home) {
        home = { ...home, queue: home.queue.filter((x) => x.item.id !== q.item.id) };
      }
    } catch {
      // Ignore transient dismiss error
    }
  }

  async function answerReview(titleId: number, verdict: ApiVerdict | null) {
    try {
      if (verdict) {
        await api.setVerdict(titleId, verdict);
      } else {
        await api.dismissReview();
      }
      if (home) {
        home = { ...home, review: home.review.filter((t) => t.id !== titleId) };
      }
    } catch {
      // Ignore
    }
  }

  $effect(() => {
    if (!home || changes > home.changes) untrack(() => void loadHome());
    else if (!heroItem) untrack(() => {
      const first = home && firstItem(home);
      if (first) land(first);
    });
  });

  // An empty home while the first scan runs is read again once the scan indexes titles or ends.
  $effect(() => {
    if (!hasSources || loading || !home || home.rows.length || home.queue.length || home.watchlist.length) return;
    let live = true;
    const titles = (s: SourcesResponse) => s.sources.reduce((n, x) => n + x.titles, 0);
    void (async () => {
      let src = await api.sources();
      const before = titles(src);
      if (!src.scan_progress) return;
      while (live && src.scan_progress && titles(src) === before) {
        await api.changes(src.changes);
        src = await api.sources();
      }
      if (live) await loadHome();
    })().catch(() => {});
    return () => {
      live = false;
    };
  });

  let heroBackdropUrl = $derived(backdropId !== null ? api.artworkUrl('backdrop', backdropId) : '');
  // only the detail of the title shown: a late answer for another title is never drawn under it
  let shown = $derived(heroDetail && heroDetail.item.id === heroItem?.id ? heroDetail : null);
  // Director, genre, year and runtime on one line, as the tvOS hero says them.
  let heroMeta = $derived(
    [
      shown?.detail.directors[0]?.name,
      shown?.detail.genres[0],
      heroItem?.year,
      shown?.detail.runtime_secs ? formatDuration(shown.detail.runtime_secs, lang) : '',
    ]
      .filter(Boolean)
      .join('  ·  '),
  );
  // A taste vein, or the taste a title belongs to when nothing else says why, opens the taste screen.
  let heroDoor = $derived.by(() => {
    const ev = shown?.evidence;
    if (ev?.kind === 'vein') return ev.leader;
    return ev ? '' : (shown?.taste?.leader ?? '');
  });

  // the lane of each reason, in screen order, for the hero's room
  let lanes = $derived.by(() => {
    let n = 0;
    return {
      tonight: home?.tonight?.cards.length ? n++ : -1,
      queue: home?.queue.length ? n++ : -1,
      watchlist: home?.watchlist.length ? n++ : -1,
      rows: home?.rows.map((r) => (r.items.length ? n++ : -1)) ?? [],
    };
  });
</script>

<svelte:window onfocusin={onFocusIn} />

<div class="home-screen">
  {#if loading && !home}
    <div class="empty-state">
      <p class="t-label">{translate(lang, 'common.loading')}</p>
    </div>
  {:else if error}
    <div class="empty-state">
      <h1 class="t-title">{error}</h1>
      <button type="button" class="btn btn-primary" onclick={loadHome}>
        {translate(lang, 'common.retry')}
      </button>
    </div>
  {:else if !hasSources && (!home || (home.rows.length === 0 && home.queue.length === 0))}
    <div class="empty-state">
      <h1 class="t-display">{translate(lang, 'home.welcomeTitle')}</h1>
      <p class="empty-body">{translate(lang, 'home.welcomeBody')}</p>
      <button type="button" class="btn btn-primary" onclick={onOpenSettings}>
        {translate(lang, 'home.openSettings')}
      </button>
    </div>
  {:else if home && home.rows.length === 0 && home.queue.length === 0 && home.watchlist.length === 0}
    <div class="empty-state">
      <h1 class="t-title">
        {translate(lang, scanning ? 'home.scanningTitle' : 'home.emptyTitle')}
      </h1>
      <p class="empty-body">
        {translate(lang, scanning ? 'home.scanningBody' : 'home.emptyBody')}
      </p>
      <button type="button" class="btn" onclick={loadHome}>
        {translate(lang, 'common.retry')}
      </button>
    </div>
  {:else if home}
    <div class="hero-backdrop" aria-hidden="true">
      {#if !backdropFailed && heroBackdropUrl}
        <img src={heroBackdropUrl} alt="" onerror={() => (backdropFailed = true)} />
      {/if}
      <div class="hero-scrim"></div>
    </div>

    {#snippet hero(n: number)}
      {#if heroItem && n === lane}
        <section class="hero" bind:this={room}>
          <h1 class="t-display hero-title" class:wrapped={heroItem.name.length > 18}>{heroItem.name}</h1>
          <p class="hero-meta t-tabular">{heroMeta}</p>
          <p class="hero-overview">{shown?.detail.overview ?? ''}</p>
          <div class="hero-band">
            {#if heroDoor && n === 0}
              <button type="button" class="taste-door lit" data-focus-key="home:taste" onclick={onOpenTaste}>
                {translate(lang, 'evidence.vein', { leader: heroDoor })}
              </button>
            {:else if shown?.evidence}
              <span>{formatEvidence(shown.evidence, lang)}</span>
            {/if}
          </div>
        </section>
      {/if}
    {/snippet}

    <div class="bands">
      {#if home.tonight && home.tonight.cards.length > 0}
        {@const trio = home.tonight}
        {@render hero(lanes.tonight)}
        <PosterRow
          lane={lanes.tonight}
          title={translate(lang, trio.afternoon ? 'tonight.afternoon' : 'tonight.title')}
          items={[...trio.cards.map((c) => c.item), ...trio.more]}
          {lang}
          focusPrefix="home:tonight"
          onOpen={(item) => {
            const role = trio.cards.find((c) => c.item.id === item.id)?.role;
            const surface =
              role === 'safe_bet' ? 'tonight_safe' : role === 'gamble' ? 'tonight_gamble'
              : role === 'familiar' ? 'tonight_familiar' : 'tonight_more';
            onOpenTitle(item.id, { surface });
          }}
          onFocusItem={selectHero}
        />
      {/if}
      <!-- Evening review prompt (yesterday's finished film) -->
      {#if home.review.length > 0}
        {@const rev = home.review[0]}
        <section class="review-wrap">
          <div class="review-bar glass-panel">
            <div class="review-copy">
              <span class="t-label">{translate(lang, 'detail.verdict')}</span>
              <strong>{translate(lang, 'review.line', { title: rev.name })}</strong>
            </div>
            <div class="review-actions">
              <button type="button" class="btn btn-sm btn-accent" onclick={() => answerReview(rev.id, 'loved')}>
                {translate(lang, 'review.loved')}
              </button>
              <button type="button" class="btn btn-sm" onclick={() => answerReview(rev.id, 'up')}>
                {translate(lang, 'review.up')}
              </button>
              <button type="button" class="btn btn-sm" onclick={() => answerReview(rev.id, 'down')}>
                {translate(lang, 'review.down')}
              </button>
              <button type="button" class="chip" onclick={() => answerReview(rev.id, null)}>
                {translate(lang, 'review.later')}
              </button>
            </div>
          </div>
        </section>
      {/if}

      <!-- Continue Watching / Up Next landscape rail -->
      {#if home.queue.length > 0}
        {@render hero(lanes.queue)}
        <section class="queue-band" data-lane={lanes.queue}>
          <div class="row-header">
            <h2 class="t-row-title">{translate(lang, 'row.continue')}</h2>
          </div>
          <div class="rail" data-focus-section>
            {#each home.queue as q (q.item.id)}
              {@const pct = q.duration_secs > 0 ? q.position_secs / q.duration_secs : 0}
              {@const epCode = formatEpisodeCode(q.season, q.episode, lang)}
              {@const remaining =
                q.duration_secs > q.position_secs
                  ? translate(lang, 'tonight.left', {
                      time: formatDuration(q.duration_secs - q.position_secs, lang),
                    })
                  : ''}
              <PosterCard
                item={q.item}
                {lang}
                landscape={true}
                progress={pct}
                badge={epCode}
                focusKey={`home:queue:${q.item.id}`}
                subtitle={[epCode, remaining].filter(Boolean).join(' · ')}
                onOpen={() => onPlay(q.item.id, q.resume_file_id ?? undefined, { surface: 'queue' })}
                onFocusItem={selectHero}
                onDismiss={() => dismissQueue(q)}
              />
            {/each}
          </div>
        </section>
      {/if}

      <!-- Watchlist rail -->
      {#if home.watchlist.length > 0}
        {@render hero(lanes.watchlist)}
        <PosterRow
          lane={lanes.watchlist}
          title={translate(lang, 'row.watchlist')}
          items={home.watchlist}
          {lang}
          focusPrefix="home:watchlist"
          onOpen={(item) => onOpenTitle(item.id, { surface: 'home_row', reason: { type: 'watchlist' } })}
          onFocusItem={selectHero}
        />
      {/if}

      <!-- Personalized recommendation rows -->
      {#each home.rows as row, idx (idx)}
        {@const heading = formatHomeReason(row.reason, lang)}
        {#if row.items.length > 0}
          {@render hero(lanes.rows[idx])}
          <PosterRow
            lane={lanes.rows[idx]}
            title={heading.title}
            subtitle={heading.subtitle}
            items={row.items}
            places={row.places}
            {lang}
            focusPrefix={`home:row-${idx}`}
            onOpen={(item) => onOpenTitle(item.id, { surface: 'home_row', reason: row.reason })}
            onFocusItem={selectHero}
            onSeeAll={() => onOpenRow(heading.title, row.reason)}
          />
        {/if}
      {/each}
      <p class="home-end t-label">{translate(lang, 'home.end')}</p>
    </div>
  {/if}
</div>

<style>
  .home-screen {
    min-height: 100vh;
    padding-bottom: var(--s64);
  }

  .empty-state {
    min-height: 82vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    gap: var(--s24);
    padding: var(--s64) var(--gutter);
    max-width: 640px;
    margin: 0 auto;
  }

  .empty-body {
    margin: 0;
    color: var(--text-secondary);
    font-size: 16px;
    line-height: 1.55;
  }

  /* The room open over the reason under the remote: fixed bands, so a title change never moves the
     rails, and in place of the gap between two reasons. */
  .hero {
    width: 1120px;
    margin: 0 var(--gutter) calc(72px - var(--s24));
    display: flex;
    flex-direction: column;
    gap: var(--s16);
  }

  .hero:not(:first-child) {
    margin-top: calc(-1 * var(--s24));
  }

  .hero-backdrop {
    position: fixed;
    inset: 0;
    z-index: 0;
    background: var(--bg-0);
  }

  .hero-backdrop img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center 22%;
    transition: opacity var(--dur-backdrop) ease-out;
  }

  .hero-scrim {
    position: absolute;
    inset: 0;
    background:
      linear-gradient(90deg, rgba(11, 11, 15, 0.9) 0%, rgba(11, 11, 15, 0.4) 60%, transparent 100%),
      linear-gradient(to top, var(--bg-0) 0%, rgba(11, 11, 15, 0.6) 45%, transparent 100%);
  }

  .hero-title {
    margin: 0;
    height: 180px;
    display: flex;
    align-items: flex-end;
    white-space: nowrap;
  }

  .hero-title.wrapped {
    font-size: 72px;
    max-width: 1120px;
    white-space: normal;
  }

  .hero-meta {
    margin: 0;
    height: 36px;
    font-size: var(--type-body);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .hero-overview {
    margin: 0;
    height: calc(2 * 28px);
    color: var(--text);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .hero-band {
    height: 44px;
    display: flex;
    align-items: flex-end;
    color: var(--text);
  }

  .taste-door {
    margin-left: calc(-1 * var(--s16));
    padding: var(--s8) var(--s16);
    border-radius: var(--radius-pill);
    font-size: var(--type-caption);
  }

  .bands {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    gap: var(--s24);
    padding: calc(var(--nav-height) + var(--s24)) 0 var(--s64);
  }

  .home-end {
    margin: calc(var(--s64) - var(--s24)) 0 0;
    padding: 0 var(--gutter);
  }

  .review-wrap {
    padding: 0 var(--gutter);
  }

  .review-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: var(--s16);
    padding: 14px 20px;
  }

  .review-copy {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .review-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .queue-band {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .row-header {
    padding: 0 var(--gutter);
  }

  .row-header h2 {
    margin: 0;
  }

  .rail {
    display: flex;
    gap: var(--s16);
    overflow-x: auto;
    padding: 12px var(--gutter) 14px;
    scroll-padding-inline: var(--gutter);
    scrollbar-width: none;
  }

  .rail::-webkit-scrollbar {
    display: none;
  }

</style>
