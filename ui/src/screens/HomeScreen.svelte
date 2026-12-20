<script module lang="ts">
  import type { HomeResponse } from '../lib/types.ts';

  // Kept over a tab switch, as the tvOS shell keeps its home model: a return finds the rails as they were.
  let kept: HomeResponse | null = null;
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { api } from '../lib/api.ts';
  import { fitDisplay, formatDuration, formatEvidence, formatHomeReason } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    ApiVerdict,
    DetailResponse,
    HomeReason,
    Lang,
    LaunchSurface,
    SagaPlace,
    SourcesResponse,
    TitleItem,
  } from '../lib/types.ts';
  import PosterRow from '../components/PosterRow.svelte';

  interface Props {
    lang: Lang;
    hasSources: boolean;
    scanning: boolean;
    /** The host's changes count a write answered: a home read before it is read again. */
    changes?: number;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    onOpenRow: (title: string, reason: HomeReason) => void;
    onOpenSettings: () => void;
    onOpenTaste: () => void;
    onPlay: (titleId: number, fileId: number) => void;
  }

  let {
    lang,
    hasSources,
    scanning,
    changes = 0,
    onOpenTitle,
    onOpenRow,
    onOpenSettings,
    onOpenTaste,
    onPlay,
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
  let titleEl = $state<HTMLElement>();
  $effect(() => {
    if (titleEl && heroItem) fitDisplay(titleEl);
  });

  async function loadHome() {
    loading = true;
    error = '';
    try {
      const data = await api.home();
      if (data.rows.length === 0 && data.queue.length === 0) {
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
    data.queue[0]?.item ?? data.tonight?.cards[0]?.item ?? data.rows.find((r) => r.items.length > 0)?.items[0] ?? null;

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
      lane = next;
    } else if (!sweeping) {
      return land(item);
    }
    settling = window.setTimeout(() => land(item), REST);
  }

  // Back at the bar, the screen is its first one again, with the first title. Into another lane, or into
  // the lanes from the bar or a return, the open room scrolls 24 under the top of the screen, the bar off it.
  let browsing = $state(false);
  async function onFocusIn(e: FocusEvent) {
    if (!(e.target instanceof Element) || !home) return;
    browsing = !e.target.closest('.bar');
    if (!browsing) {
      window.scrollTo({ top: 0, behavior: 'instant' });
      if (lane === 0) return;
      clearTimeout(settling);
      const first = firstItem(home);
      if (first) land(first);
      lane = 0;
      return;
    }
    const at = e.target.closest('[data-lane]');
    if (!at || (e.relatedTarget instanceof Element && e.relatedTarget.closest('[data-lane]') === at)) return;
    await tick();
    if (room) window.scrollTo({ top: room.getBoundingClientRect().top + window.scrollY - 24, behavior: 'instant' });
  }

  $effect(() => () => clearTimeout(settling));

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
    if (!hasSources || loading || !home || home.rows.length || home.queue.length) return;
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
      // the tones are one fact, said as a list inside the line's own dots
      shown?.detail.tones.map((t) => translate(lang, `tone.${t}`)).join(', ').replace(/^./, (c) => c.toUpperCase()),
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

  interface Lane {
    title: string;
    subtitle?: string;
    reason: HomeReason;
    items: TitleItem[];
    places?: SagaPlace[];
    key: string;
    open: (item: TitleItem) => void;
  }

  // What was started first, then the evening, then every reason the core dealt (the list leads them), as
  // tvOS lays them. A lane is its place: one coming in above keeps the remote where it was, on the screen.
  let laid = $derived.by((): Lane[] => {
    if (!home) return [];
    const out: Lane[] = [];
    if (home.queue.length > 0) {
      out.push({
        title: translate(lang, 'row.upNext'),
        reason: { type: 'up_next' },
        items: home.queue.map((q) => q.item),
        key: 'home:queue',
        open: (item) => onOpenTitle(item.id, { surface: 'queue' }),
      });
    }
    const trio = home.tonight;
    if (trio && trio.cards.length > 0) {
      out.push({
        title: translate(lang, trio.afternoon ? 'tonight.afternoon' : 'tonight.title'),
        reason: { type: 'tonight' },
        items: [...trio.cards.map((c) => c.item), ...trio.more],
        key: 'home:tonight',
        open: (item) => {
          const role = trio.cards.find((c) => c.item.id === item.id)?.role;
          const surface =
            role === 'safe_bet' ? 'tonight_safe' : role === 'gamble' ? 'tonight_gamble'
            : role === 'familiar' ? 'tonight_familiar' : 'tonight_more';
          onOpenTitle(item.id, { surface });
        },
      });
    }
    home.rows.forEach((row, idx) => {
      if (row.items.length === 0) return;
      const heading = formatHomeReason(row.reason, lang);
      out.push({
        title: heading.title,
        subtitle: heading.subtitle,
        reason: row.reason,
        items: row.items,
        places: row.places,
        key: `home:row-${idx}`,
        open: (item) => onOpenTitle(item.id, { surface: 'home_row', reason: row.reason }),
      });
    });
    return out;
  });
  let resume = $derived(new Map(home?.queue.map((q) => [q.item.id, q])));

  // The moods close the head of the screen: under the list when the core deals one, else under the evening.
  let moodAt = $derived(Math.max(laid.map((l) => l.reason.type === 'watchlist' || !l.key.startsWith('home:row-')).lastIndexOf(true), 0));
  // the shuffle's tile, drawn with the evening's films and each mood's first, plays one of the evening's
  let randomIds = $derived.by(() => {
    const cards = home?.tonight?.cards ?? [];
    if (cards.length === 0) return [];
    const ids = cards.map((c) => c.item.id);
    for (const m of home?.moods ?? []) if (m.title_ids[0] !== undefined && !ids.includes(m.title_ids[0])) ids.push(m.title_ids[0]);
    return ids;
  });
  function playSomething() {
    const playable = (home?.tonight?.cards ?? []).filter((c) => c.item.first_file_id != null);
    const card = playable[Math.floor(Math.random() * playable.length)];
    if (card?.item.first_file_id != null) onPlay(card.item.id, card.item.first_file_id);
  }
  // each mood's card in its own colour, as a hue; the shuffle's is its own
  const HUES: Record<string, number> = { light: 42, gripping: 4, moving: 330, chills: 205, escape: 150, mind: 265, cosy: 24 };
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
  {:else if home && home.rows.length === 0 && home.queue.length === 0}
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
          <h1 class="t-display hero-title" bind:this={titleEl}>{heroItem.name}</h1>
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

    <!-- a mood as a card in its own colour: its name, what it is for, and three of its posters along the foot -->
    {#snippet tile(name: string, line: string, ids: number[])}
      <span class="mood-name">
        {#if ids === randomIds}
          <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 7h4l10 10h4M3 17h4l10-10h4M18 4l3 3-3 3M18 14l3 3-3 3" /></svg>
        {/if}
        {name}
      </span>
      <span class="mood-line">{translate(lang, line)}</span>
      <span class="mood-posters">
        {#each ids.slice(0, 3) as id (id)}
          <span><img src={api.artworkUrl('poster', id)} alt="" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.display = 'none')} /></span>
        {/each}
      </span>
    {/snippet}

    <div class="bands">
      {#each laid as l, i (i)}
        {@render hero(i)}
        {#if i === 0}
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
        {/if}
        <!-- down from the bar starts the first lane at its head, the title the hero shows; between lanes
             the remote keeps its column -->
        <PosterRow
          lane={i}
          entry={i === 0 && !browsing ? 'head' : undefined}
          title={l.title}
          subtitle={l.subtitle}
          items={l.items}
          places={l.places}
          {resume}
          {lang}
          focusPrefix={l.key}
          onOpen={l.open}
          onFocusItem={selectHero}
          onSeeAll={() => onOpenRow(l.title, l.reason)}
        />
        {#if i === moodAt && home.moods.length > 0}
          <!-- ideas right under the head of the screen, for when none of it calls -->
          <section class="moods">
            <h2 class="t-row-title">{translate(lang, 'mood.title')}</h2>
            <div class="mood-rail" data-focus-section>
              {#each home.moods as mood (mood.key)}
                {@const name = translate(lang, `mood.${mood.key}`)}
                <button
                  type="button"
                  class="mood"
                  style:--hue={HUES[mood.key] ?? 256}
                  onclick={() => onOpenRow(name, { type: 'mood', key: mood.key })}
                >
                  {@render tile(name, `moodLine.${mood.key}`, mood.title_ids)}
                </button>
              {/each}
              {#if randomIds.length > 0}
                <button type="button" class="mood shuffle" onclick={playSomething}>
                  {@render tile(translate(lang, 'home.random'), 'moodLine.random', randomIds)}
                </button>
              {/if}
            </div>
          </section>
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
    max-width: 1120px;
    height: 180px;
    display: flex;
    align-items: flex-end;
    white-space: nowrap;
  }

  .hero-title:global(.wrapped) {
    font-size: 72px;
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

  .moods {
    margin-top: calc(var(--s8) - var(--s24));
  }

  .moods h2 {
    margin: 0;
    padding: 0 var(--gutter);
  }

  .mood-rail {
    display: flex;
    gap: var(--s24);
    overflow-x: auto;
    padding: 32px var(--gutter);
    scrollbar-width: none;
  }

  /* tvOS's MoodTile: hue, saturation 0.45 and brightness 0.3 (0.42 focused) in HSB, said in HSL */
  .mood {
    flex: none;
    position: relative;
    width: 340px;
    height: 290px;
    padding: var(--s24);
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--s8);
    border: 0;
    border-radius: var(--radius-card);
    background: hsl(var(--hue) 29% 23%);
    color: var(--white);
    text-align: left;
    transition:
      transform var(--dur-focus) ease-out,
      background-color var(--dur-focus) ease-out;
  }

  .mood.shuffle {
    background: hsl(256 29% 20%);
  }

  .mood:focus-visible,
  .mood:hover {
    outline: none;
    transform: scale(1.1);
    background: hsl(var(--hue) 29% 33%);
  }

  .mood.shuffle:focus-visible,
  .mood.shuffle:hover {
    background: hsl(256 29% 28%);
  }

  .mood-name {
    display: flex;
    align-items: center;
    gap: var(--s16);
    font-family: var(--font-display);
    font-size: var(--type-headline);
    font-weight: 700;
    white-space: nowrap;
  }

  .mood-name svg {
    width: 34px;
    height: 34px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
  }

  .mood-line {
    font-size: var(--type-caption);
    color: rgb(255 255 255 / 0.75);
    white-space: nowrap;
  }

  .mood-posters {
    position: absolute;
    left: var(--s24);
    bottom: var(--s24);
    display: flex;
    gap: 10px;
  }

  .mood-posters span {
    width: 88px;
    height: 132px;
    border-radius: 4px;
    overflow: hidden;
    background: var(--bg-2);
    box-shadow: 0 6px 10px rgb(0 0 0 / 0.5);
    transition: transform var(--dur-focus) ease-out;
  }

  .mood-posters img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  /* under the remote the posters rise and sway, each on its own beat; at rest they hold still */
  .mood:focus-visible .mood-posters span {
    transform: translateY(-7px);
    animation: sway 3.2s ease-in-out infinite alternate;
  }

  .mood:focus-visible .mood-posters span:nth-child(2) {
    --tilt: -2.5deg;
    animation-duration: 3.9s;
  }

  .mood:focus-visible .mood-posters span:nth-child(3) {
    animation-duration: 4.6s;
  }

  @keyframes sway {
    from {
      transform: translateY(-7px) rotate(calc(-1 * var(--tilt, 2.5deg)));
    }
    to {
      transform: translateY(-17px) rotate(var(--tilt, 2.5deg));
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .mood:focus-visible .mood-posters span {
      animation: none;
    }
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
</style>
