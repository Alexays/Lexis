<script lang="ts">
  import { tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { restoreFocus } from '../lib/focus.ts';
  import { formatDuration, formatEpisodeCode, formatHomeReason, formatTimecode, mediaBadges } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    ApiVerdict,
    DetailResponse,
    HomeReason,
    HomeResponse,
    Lang,
    LaunchSurface,
    QueueItem,
    TitleItem,
  } from '../lib/types.ts';
  import Badges from '../components/Badges.svelte';
  import PosterCard from '../components/PosterCard.svelte';
  import PosterRow from '../components/PosterRow.svelte';

  interface Props {
    lang: Lang;
    hasSources: boolean;
    scanning: boolean;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    onPlay: (titleId: number, fileId?: number, surface?: LaunchSurface) => void;
    onOpenRow: (title: string, subtitle: string | undefined, reason: HomeReason) => void;
    onOpenSettings: () => void;
  }

  let {
    lang,
    hasSources,
    scanning,
    onOpenTitle,
    onPlay,
    onOpenRow,
    onOpenSettings,
  }: Props = $props();

  let home = $state<HomeResponse | null>(null);
  let loading = $state(true);
  let error = $state('');
  let heroItem = $state<TitleItem | null>(null);
  let heroDetail = $state<DetailResponse | null>(null);
  let backdropFailed = $state(false);
  let heroDetailId = 0;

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
      home = data;
      void api.recordHomeOpen().catch(() => {});
      const first =
        data.tonight?.cards[0]?.item ??
        data.queue[0]?.item ??
        data.rows.find((r) => r.items.length > 0)?.items[0] ??
        null;
      if (first) {
        selectHero(first);
      }
      await tick();
      restoreFocus('home');
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      loading = false;
    }
  }

  function selectHero(item: TitleItem) {
    if (heroItem?.id === item.id) return;
    heroItem = item;
    backdropFailed = false;
    const reqId = ++heroDetailId;
    void api
      .detail(item.id)
      .then((d) => {
        if (reqId === heroDetailId) {
          heroDetail = d;
        }
      })
      .catch(() => {});
  }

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
    void loadHome();
  });

  // When a fresh launch has sources whose initial background scan is still running,
  // re-check briefly until titles appear, then stop completely (zero idle timers).
  $effect(() => {
    if (!hasSources || loading) return;
    const isEmpty =
      home !== null &&
      home.rows.length === 0 &&
      home.queue.length === 0 &&
      home.watchlist.length === 0;
    if (!isEmpty) return;

    let attempts = 0;
    const timer = window.setInterval(async () => {
      attempts += 1;
      try {
        const src = await api.sources();
        const stillScanning = src.scan_progress !== null;
        const hasIndexed = src.sources.some((s) => s.titles > 0);
        if (hasIndexed || (!stillScanning && attempts >= 2)) {
          window.clearInterval(timer);
          await loadHome();
        } else if (attempts >= 10) {
          window.clearInterval(timer);
        }
      } catch {
        window.clearInterval(timer);
      }
    }, 800);
    return () => window.clearInterval(timer);
  });

  let heroBackdropUrl = $derived(heroItem ? api.artworkUrl('backdrop', heroItem.id) : '');
  let heroBadges = $derived(mediaBadges(heroDetail?.detail.media ?? null));
  let heroResumeSecs = $derived(heroDetail?.detail.resume_position_secs ?? 0);
  let heroResumeFileId = $derived(heroDetail?.detail.resume_file_id ?? undefined);
  let heroRuntime = $derived(
    heroDetail ? formatDuration(heroDetail.detail.runtime_secs, lang) : '',
  );
  let heroDirectors = $derived(
    heroDetail?.detail.directors.slice(0, 2).map((d) => d.name).join(', ') ?? '',
  );
  let totalOffered = $derived.by(() => {
    if (!home) return 0;
    const ids = new Set<number>();
    for (const r of home.rows) for (const it of r.items) ids.add(it.id);
    return ids.size;
  });
</script>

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
    <!-- Ambient hero banner -->
    {#if heroItem}
      <section class="hero">
        <div class="hero-backdrop" aria-hidden="true">
          {#if !backdropFailed && heroBackdropUrl}
            <img
              src={heroBackdropUrl}
              alt=""
              onerror={() => (backdropFailed = true)}
            />
          {/if}
          <div class="hero-scrim"></div>
        </div>

        <div class="hero-content">
          <div class="hero-meta">
            {#if heroDirectors}
              <span>{heroDirectors}</span>
            {/if}
            {#if heroItem.year}
              <span class="t-tabular">{heroItem.year}</span>
            {/if}
            {#if heroRuntime}
              <span class="t-tabular">{heroRuntime}</span>
            {/if}
            {#if heroDetail?.detail.audience}
              <span class="t-tabular">{heroDetail.detail.audience.value.toFixed(1)}/10</span>
            {/if}
            <Badges items={heroBadges} />
          </div>

          <h1 class="t-display hero-title">{heroItem.name}</h1>

          {#if heroDetail?.detail.overview}
            <p class="hero-overview">{heroDetail.detail.overview}</p>
          {/if}

          <div class="hero-actions">
            <button
              type="button"
              class="btn btn-primary"
              data-focus-key="home:hero-play"
              onclick={() =>
                heroItem &&
                onPlay(heroItem.id, heroResumeFileId, { surface: 'other' })}
            >
              {#if heroResumeSecs > 0}
                ▶ {translate(lang, 'home.resume', { time: formatTimecode(heroResumeSecs) })}
              {:else}
                ▶ {translate(lang, 'home.play')}
              {/if}
            </button>
            <button
              type="button"
              class="btn"
              data-focus-key="home:hero-details"
              onclick={() => heroItem && onOpenTitle(heroItem.id, { surface: 'other' })}
            >
              {translate(lang, 'home.details')}
            </button>
          </div>
        </div>
      </section>
    {/if}

    <div class="bands">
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
        <section class="queue-band">
          <div class="row-header">
            <h2 class="t-row-title">{translate(lang, 'row.continue')}</h2>
          </div>
          <div class="rail">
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
        <PosterRow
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
          <PosterRow
            title={heading.title}
            subtitle={heading.subtitle}
            items={row.items}
            places={row.places}
            {lang}
            more={row.more}
            focusPrefix={`home:row-${idx}`}
            onOpen={(item) => onOpenTitle(item.id, { surface: 'home_row', reason: row.reason })}
            onFocusItem={selectHero}
            onSeeAll={() => onOpenRow(heading.title, heading.subtitle, row.reason)}
          />
        {/if}
      {/each}

      {#if home.rows.length > 0}
        <footer class="home-footer">
          <span class="t-label">
            {translate(lang, 'home.reasons', { count: home.rows.length, titles: totalOffered })}
          </span>
        </footer>
      {/if}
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

  .hero {
    position: relative;
    min-height: clamp(360px, 50vh, 490px);
    display: flex;
    align-items: flex-end;
    padding: calc(var(--nav-height) + var(--s24)) var(--gutter) var(--s40);
    overflow: hidden;
  }

  .hero-backdrop {
    position: absolute;
    inset: 0;
    z-index: 0;
    background:
      radial-gradient(ellipse 70% 80% at 75% 25%, rgba(182, 156, 255, 0.14), transparent 65%),
      var(--bg-0);
  }

  .hero-backdrop img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center 22%;
    opacity: 0.46;
    transition: opacity var(--dur-backdrop) var(--ease-calm);
  }

  .hero-scrim {
    position: absolute;
    inset: 0;
    background:
      linear-gradient(90deg, rgba(11, 11, 15, 0.94) 0%, rgba(11, 11, 15, 0.56) 52%, rgba(11, 11, 15, 0.18) 100%),
      linear-gradient(to top, var(--bg-0) 0%, rgba(11, 11, 15, 0.5) 38%, rgba(11, 11, 15, 0.1) 100%);
  }

  .hero-content {
    position: relative;
    z-index: 1;
    max-width: 720px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .hero-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    font-size: 13.5px;
    font-weight: 500;
    color: var(--text-secondary);
  }

  .hero-title {
    margin: 0;
  }

  .hero-overview {
    margin: 0;
    max-width: 600px;
    font-size: 15px;
    line-height: 1.5;
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .hero-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    padding-top: 4px;
  }

  .bands {
    display: flex;
    flex-direction: column;
    gap: var(--s24);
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

  .home-footer {
    padding: var(--s24) var(--gutter) 0;
    text-align: center;
  }
</style>
