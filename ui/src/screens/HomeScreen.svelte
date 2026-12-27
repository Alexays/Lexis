<script module lang="ts">
  import type { HomeResponse } from '../lib/types.ts';

  // Kept over a tab switch, as the tvOS shell keeps its home model: a return finds the rails as they were.
  let kept: HomeResponse | null = null;
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import { api, onIndexed } from '../lib/api.ts';
  import { screenRead } from '../lib/focus.ts';
  import { formatDuration, formatHomeReason } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    ApiVerdict,
    DetailResponse,
    HomeReason,
    Lang,
    LaunchSurface,
    SagaPlace,
    TitleItem,
    TonightRole,
  } from '../lib/types.ts';
  import type { Light } from '../lib/light.ts';
  import Backdrop from '../components/Backdrop.svelte';
  import Hero from '../components/Hero.svelte';
  import Logo from '../components/Logo.svelte';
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
  }

  let {
    lang,
    hasSources,
    scanning,
    changes = 0,
    onOpenTitle,
    onOpenRow,
    onOpenSettings,
  }: Props = $props();

  let home = $state<HomeResponse | null>(kept);
  let loading = $state(!kept);
  let error = $state('');
  // The title under the remote, whose picture is behind the screen, and what was read of the titles met.
  let heroItem = $state<TitleItem | null>(null);
  let details = $state.raw(new Map<number, DetailResponse>());
  let light = $state<Light | null>(null);
  // The lane the remote is in, -1 on the three choices and under a pointer, which scrolls by itself.
  let lane = $state(-1);
  // The remote is on the moods, which have no title to hold over them.
  let onMoods = $state(false);
  let root = $state<HTMLElement>();

  let opened = false;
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
      home = data;
      kept = data.rows.length || data.queue.length ? data : null;
      details = new Map();
      if (heroItem) read(heroItem.id);
      if (!opened) {
        opened = true;
        void api.recordHomeOpen().catch(() => {});
      }
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      loading = false;
    }
  }

  // A step lands its title at once; a sweep (steps closer than REST) lands once, on the card it ends
  // on, and only then are the backdrop decoded and the detail read.
  const REST = 180;
  let moved = -REST;
  let settling = 0;

  function read(id: number) {
    if (details.has(id)) return;
    void api
      .detail(id)
      .then((d) => (details = new Map(details).set(id, d)))
      .catch(() => {});
  }

  function land(item: TitleItem) {
    heroItem = item;
    read(item.id);
  }

  function selectHero(item: TitleItem) {
    if (heroItem?.id === item.id) return;
    clearTimeout(settling);
    const sweeping = performance.now() - moved < REST;
    moved = performance.now();
    if (!sweeping) return land(item);
    settling = window.setTimeout(() => land(item), REST);
  }

  function onFocusIn(e: FocusEvent) {
    if (!(e.target instanceof Element) || !root?.offsetParent || !e.target.matches(':focus-visible')) return;
    const at = e.target.closest<HTMLElement>('[data-lane]');
    lane = at ? Number(at.dataset.lane) : -1;
    onMoods = !!at?.matches('.mood-rail');
    if (!at) now = Date.now();
  }

  // A page scrolled by anything but the remote leaves its lane: the title held over it goes too.
  function onScrollEnd() {
    if (lane < 0 || !root?.offsetParent) return;
    const top = document.activeElement?.closest('.lane')?.getBoundingClientRect().top;
    if (top === undefined || Math.abs(top / innerHeight - 0.58) > 0.05) lane = -1;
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
        if (kept) kept = { ...kept, review: home.review };
      }
    } catch {
      // Ignore
    }
  }

  $effect(() => {
    if (!home || changes > home.changes) untrack(() => void loadHome());
  });

  // What the evening proposes, dealt by three: what is started, the core's safe bet and its gamble, then
  // its other picks and the head of each reason, else whatever the home holds.
  interface Pick {
    item: TitleItem;
    role?: TonightRole;
    surface: LaunchSurface;
  }
  const ROLE = {
    safe_bet: { label: 'tonight.safe', surface: 'tonight_safe' },
    gamble: { label: 'tonight.gamble', surface: 'tonight_gamble' },
    familiar: { label: 'tonight.familiar', surface: 'tonight_familiar' },
  } as const;
  let deck = $derived.by((): Pick[] => {
    if (!home) return [];
    const { tonight, queue, rows } = home;
    const cards = (tonight?.cards ?? []).map(({ item, role }): Pick => ({ item, role, surface: { surface: ROLE[role].surface } }));
    const as = (role: TonightRole) => cards.filter((c) => c.role === role);
    const started = queue.map(({ item }): Pick => ({ item, surface: { surface: 'queue' } }));
    const familiar = as('familiar');
    const left = started.shift() ?? familiar.shift();
    const reasons = rows.filter((r) => r.reason.type !== 'watchlist');
    const of = (row: (typeof rows)[number], items: TitleItem[]) => items.map((item): Pick => ({ item, surface: { surface: 'home_row', reason: row.reason } }));
    const ideas = [
      ...as('safe_bet'),
      ...as('gamble'),
      ...familiar,
      ...(tonight?.more ?? []).map((item): Pick => ({ item, surface: { surface: 'tonight_more' } })),
      ...reasons.flatMap((r) => of(r, r.items.slice(0, 1))),
    ];
    const queued = new Set(queue.map((q) => q.item.id));
    const dealt = new Map<number, Pick>();
    const deal = (picks: Pick[]) => picks.forEach((p) => dealt.has(p.item.id) || dealt.set(p.item.id, p));
    deal([...(left ? [left] : []), ...ideas.filter((p) => !queued.has(p.item.id))]);
    if (dealt.size < 3) deal([...started, ...rows.flatMap((r) => of(r, r.items.slice(0, 3)))]);
    return [...dealt.values()];
  });
  let turn = $state(0);
  let trio = $derived(deck.length > 3 ? [0, 1, 2].map((i) => deck[(turn * 3 + i) % deck.length]) : deck);
  // the choice the remote is on, the wide one until it moves
  let at = $state(1);
  $effect(() => {
    const item = lane < 0 ? (trio[at] ?? trio[0])?.item : null;
    if (item) untrack(() => selectHero(item));
  });
  $effect(() => {
    for (const { item } of trio) untrack(() => read(item.id));
  });

  // Three others at once. The core learns that its safe bet was passed on, and what it deals in its place is met once
  // the deck has gone round.
  function passOn() {
    const refused = home?.tonight?.passes_left ? trio.find((p) => p.role === 'safe_bet')?.item.id : undefined;
    turn++;
    at = 1;
    if (turn * 3 >= deck.length) {
      turn = 0;
      home = kept ?? home;
    }
    if (refused === undefined) return;
    void api
      .deferTonight(refused)
      .then(({ trio: tonight }) => {
        if (kept && tonight?.cards.length) kept = { ...kept, tonight };
      })
      .catch(() => {});
  }

  // An empty home while the first scan runs is read again once the scan indexes titles or ends.
  $effect(() => {
    if (loading || home?.scan_changes == null || home.rows.length || home.queue.length) return;
    return onIndexed(home.scan_changes, loadHome);
  });

  let shown = $derived((heroItem && details.get(heroItem.id)) ?? null);
  // the episode a series carries on with
  let lead = $derived.by(() => {
    const next = shown?.up_next;
    return next?.season && next.episode ? translate(lang, 'home.episodeLong', { season: next.season, episode: next.episode }) : '';
  });
  let resume = $derived(new Map(home?.queue.map((q) => [q.item.id, q])));
  // the hour the ends are counted from, as the remote last moved among the choices
  let now = $state(Date.now());
  // a bedtime past midnight comes after an evening's hour
  const night = (m: number) => (m < 720 ? m + 1440 : m);

  /** What tells three choices apart: when each would be over, what it is to the viewer, and what it asks of them. */
  function facts({ item, role }: Pick, wide: boolean) {
    const q = resume.get(item.id);
    const data = details.get(item.id);
    const next = data?.up_next;
    const part = next ?? data?.detail;
    const secs = q?.duration_secs ? q.duration_secs - q.position_secs : part ? part.runtime_secs - part.resume_position_secs : 0;
    const length = formatDuration(secs, lang);
    const started = !!q?.position_secs;
    const end = new Date(now + secs * 1000);
    const time = end.toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' });
    const early =
      wide && home?.tonight && !home.tonight.afternoon && night(end.getHours() * 60 + end.getMinutes()) <= night(home.tonight.bedtime_minutes);
    const tone = data?.detail.tones[0];
    const { season, episode } = q ?? next ?? {};
    return {
      when: !length ? '' : started ? translate(lang, 'tonight.left', { time: length }) : translate(lang, 'tonight.ends', { time }),
      tag: translate(lang, started ? 'tonight.finish' : q ? 'row.upNext' : role ? ROLE[role].label : 'tonight.idea'),
      line:
        season && episode
          ? translate(lang, 'home.episodeLong', { season, episode })
          : [length, length && early ? translate(lang, 'tonight.early') : tone ? translate(lang, `tonight.tone.${tone}`) : ''].filter(Boolean).join(', '),
    };
  }

  interface Lane {
    title: string;
    subtitle?: string;
    reason: HomeReason;
    items: TitleItem[];
    places?: SagaPlace[];
    key: string;
    open: (item: TitleItem) => void;
  }

  // What was started first, then every reason the core dealt (the list leads them). A lane is its place: one coming in above keeps the remote where it was, on the screen.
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
  // the lanes in view first, then one each time the screen is idle: opening the home draws little at once
  let built = $state(2);
  $effect(() => {
    if (built >= laid.length) return;
    const idle = requestIdleCallback(() => built++, { timeout: 500 });
    return () => cancelIdleCallback(idle);
  });

  // The moods close the head of the screen: under the list when the core deals one, else under what was started.
  let moodAt = $derived(Math.max(laid.map((l) => l.reason.type === 'watchlist' || !l.key.startsWith('home:row-')).lastIndexOf(true), 0));
  // each mood's card in its own colour, as a hue
  const HUES: Record<string, number> = { light: 42, gripping: 4, moving: 330, chills: 205, escape: 150, mind: 265, cosy: 24 };
</script>

<svelte:window onfocusin={onFocusIn} onscrollend={onScrollEnd} onwheel={() => (lane = -1)} ontouchmove={() => (lane = -1)} />

<div class="home-screen" bind:this={root} style:--ink={light?.ink} style:--light={light?.glow} use:screenRead={loading}>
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
      <!-- svelte-ignore a11y_autofocus -->
      <button type="button" class="btn btn-primary" autofocus onclick={onOpenSettings}>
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
    <Backdrop titleId={heroItem?.id ?? null} soft={lane < 0} bind:light />

    <section class="tonight" class:past={lane >= 0}>
      <h1>{translate(lang, home.tonight ? (home.tonight.afternoon ? 'tonight.askAfternoon' : 'tonight.ask') : 'tonight.askNow')}</h1>
      <div class="choices" data-focus-section="current">
        {#each trio as pick, i (pick.item.id)}
          {@const { when, tag, line } = facts(pick, i === 1)}
          <button
            type="button"
            class="choice"
            class:wide={i === 1}
            aria-current={i === 1 || trio.length === 1}
            aria-label={[pick.item.name, when, tag].filter(Boolean).join(', ')}
            data-focus-key="home:choice:{pick.item.id}"
            onfocus={() => (at = i)}
            onclick={() => onOpenTitle(pick.item.id, pick.surface)}
          >
            <span class="scene highlight">
              <img
                src={api.artworkUrl('backdrop', pick.item.id)}
                alt=""
                decoding="async"
                onerror={(e) => {
                  const img = e.currentTarget as HTMLImageElement;
                  const poster = api.artworkUrl('poster', pick.item.id);
                  if (img.getAttribute('src') === poster) img.hidden = true;
                  else img.src = poster;
                }}
              />
              <span class="name"><Logo as="span" titleId={pick.item.id} name={pick.item.name} /></span>
            </span>
            <span class="facts">
              <span class="when"><strong class="t-tabular">{when}</strong><span>{tag}</span></span>
              <span class="line">{line}</span>
            </span>
            {#if i === 1}<span class="about">{details.get(pick.item.id)?.detail.overview ?? ''}</span>{/if}
          </button>
        {/each}
      </div>
      {#if home.review.length > 0}
        <!-- last night's film: what did you make of it -->
        {@const rev = home.review[0]}
        <aside class="review">
          <strong>{translate(lang, 'review.line', { title: rev.name })}</strong>
          <div class="verdicts" data-focus-section>
            {#each [['up', 'detail.like'], ['down', 'detail.dislike'], [null, 'review.later']] as const as [verdict, key] (key)}
              <button type="button" class="chip" onclick={() => answerReview(rev.id, verdict)}>{translate(lang, key)}</button>
            {/each}
          </div>
        </aside>
      {/if}
      {#if deck.length > 3}
        <button type="button" class="btn others" data-focus-key="home:others" onclick={passOn}>{translate(lang, 'tonight.others')}</button>
      {/if}
    </section>

    {#if lane >= 0 && !onMoods && heroItem}
      <!-- held over the lane the remote is in; the lanes passed leave it the room -->
      <section class="hero">
        <Hero {lang} item={heroItem} data={shown} {lead} />
        <p class="overview">{(lead && shown?.up_next?.summary) || (shown?.detail.overview ?? '')}</p>
      </section>
    {/if}

    <div class="lanes">
      {#each laid.slice(0, built) as l, i (i)}
        <div class="lane" class:past={i < lane}>
          <PosterRow
            lane={i}
            entry={i === 0 && lane < 0 ? 'head' : undefined}
            title={l.title}
            subtitle={l.subtitle}
            items={l.items}
            places={l.places}
            {resume}
            {shown}
            {lang}
            focusPrefix={l.key}
            onOpen={l.open}
            onFocusItem={selectHero}
            onSeeAll={() => onOpenRow(l.title, l.reason)}
          />
        </div>
        {#if i === moodAt && home.moods.length > 0}
          <!-- ideas right under the head of the screen, for when none of it calls -->
          <section class="moods lane" class:past={i < lane}>
            <h2 class="t-row-title">{translate(lang, 'mood.title')}</h2>
            <div class="mood-rail" data-focus-section data-lane={i}>
              {#each home.moods as mood (mood.key)}
                {@const name = translate(lang, `mood.${mood.key}`)}
                <button type="button" class="mood" style:--hue={HUES[mood.key] ?? 256} onclick={() => onOpenRow(name, { type: 'mood', key: mood.key })}>
                  <strong>{name}</strong>
                  <span>{translate(lang, `moodLine.${mood.key}`)}</span>
                  <span class="mood-posters">
                    {#each mood.title_ids.slice(0, 3) as id (id)}
                      <img src={api.artworkUrl('poster', id)} alt="" loading="lazy" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')} />
                    {/each}
                  </span>
                </button>
              {/each}
            </div>
          </section>
        {/if}
      {/each}
    </div>
  {/if}
</div>

<style>
  .home-screen {
    /* where the lane under the remote stands (onScrollEnd reads it too), its cards one header lower */
    --lane-top: 58vh;
    --lane-head: 3.75rem;
    min-height: 100vh;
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
    max-width: 60rem;
    margin: 0 auto;
  }

  .empty-body {
    margin: 0;
    color: var(--text-secondary);
    font-size: var(--type-body);
    line-height: 1.5;
  }

  .tonight {
    min-height: 58.25rem;
    padding: 10.75rem var(--gutter) 2rem;
    display: grid;
    grid-template: 'title review others' auto 'choices choices choices' 1fr / auto 1fr auto;
    align-items: start;
    gap: 2.875rem 2rem;
  }

  /* any of its controls brings the head of the screen back whole */
  .tonight :global(button) {
    scroll-margin-top: 90vh;
  }

  h1 {
    grid-area: title;
    margin: 0;
    line-height: 4.25rem;
    font-size: 4rem;
    font-weight: 700;
    letter-spacing: -0.04em;
    color: var(--white);
  }

  .others {
    grid-area: others;
    min-height: 4.25rem;
    padding: 0 1.875rem;
    font-size: 1.5rem;
    font-weight: 600;
  }

  .choices {
    grid-area: choices;
    display: grid;
    grid-template-columns: 25.5rem 1fr 25.5rem;
    gap: 1.75rem;
  }

  .choice {
    min-width: 0;
    display: grid;
    align-content: start;
    column-gap: 0.5rem;
    outline: none;
    text-align: left;
    font-size: 1.5rem;
    font-weight: 500;
    color: var(--text-muted);
  }

  .scene {
    grid-column: 1 / -1;
    position: relative;
    height: 28.5rem;
    border-radius: 1.625rem;
    overflow: hidden;
    background: var(--bg-1);
    --logo-w: 18.75rem;
    --logo-h: 9.375rem;
    --logo-type: 2.75rem;
  }

  .scene img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    animation: rise var(--dur-overlay-out) ease-out;
  }

  .name {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: flex-end;
    padding: 2rem;
    background: linear-gradient(0deg, rgb(0 0 0 / 0.72), transparent 58%);
  }

  /* over the shadow of a picture under the remote */
  .facts,
  .about {
    position: relative;
  }

  .facts {
    min-width: 0;
    min-height: 5.25rem;
    margin-top: 2rem;
    padding: 0 0.25rem;
  }

  .when {
    display: flex;
    align-items: baseline;
    gap: 1.125rem;
    min-height: 2.75rem;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .when strong {
    font-size: 2.125rem;
    font-weight: 700;
    letter-spacing: -0.025em;
    color: var(--text);
  }

  .line {
    display: block;
    margin-top: 0.375rem;
    line-height: 1.3;
  }

  .about {
    align-self: start;
    margin-top: 2.25rem;
    line-height: 1.4;
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  @media (min-width: 901px) {
    .wide {
      grid-template-columns: 1fr 1fr;
    }

    .wide .scene {
      --logo-w: 25rem;
      --logo-type: 4rem;
    }
  }

  .review {
    grid-area: review;
    min-width: 0;
    min-height: 4.25rem;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 1.25rem;
  }

  .review strong {
    min-width: 0;
    font-size: 1.5rem;
    font-weight: 500;
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .verdicts {
    flex: none;
    display: flex;
    gap: 0.625rem;
  }

  .verdicts .chip {
    padding: 0.75rem 1.25rem;
    font-size: 1.375rem;
  }

  .hero {
    position: fixed;
    top: 0;
    left: var(--gutter);
    z-index: 1;
    width: 62rem;
    height: calc(var(--lane-top) - 2.75rem);
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    pointer-events: none;
    animation: rise 300ms 250ms var(--ease-calm) backwards;
  }

  @keyframes rise {
    from {
      opacity: 0;
    }
  }

  .overview {
    margin: 1.125rem 0 0;
    min-height: 2lh;
    max-width: 54rem;
    font-size: 1.625rem;
    line-height: 1.46;
    color: var(--text-secondary);
    text-wrap: pretty;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .lanes {
    display: flex;
    flex-direction: column;
    gap: var(--s16);
    /* the last lane reaches the place of the one under the remote */
    padding-bottom: calc(100vh - var(--lane-top) - var(--lane-head) - var(--poster-h));
  }

  /* a lane coming back down crosses the title held there: it shows once clear of it */
  .tonight,
  .lane {
    transition: opacity 200ms 200ms ease-out;
  }

  .past {
    opacity: 0;
    transition: opacity 100ms ease-out;
  }

  /* a card with these margins is as tall as the screen: brought into view, its lane lands on its place */
  .lanes :global(.rail > *),
  .mood {
    scroll-margin: calc(var(--lane-top) + var(--lane-head)) 0 calc(100vh - var(--lane-top) - var(--lane-head) - var(--poster-h));
  }

  .moods h2 {
    height: 2.25rem;
    margin: 0;
    padding: 0 var(--gutter);
  }

  .mood-rail {
    display: flex;
    gap: 1.375rem;
    overflow-x: auto;
    padding: 1.5rem var(--gutter);
    scroll-padding-inline: var(--gutter);
    scrollbar-width: none;
  }

  .mood {
    flex: none;
    position: relative;
    width: 22rem;
    height: var(--poster-h);
    padding: 1.5rem 1.625rem;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.25rem;
    border-radius: var(--radius-card);
    background: linear-gradient(160deg, hsl(var(--hue) 46% 34%), hsl(var(--hue) 50% 16%));
    box-shadow: var(--shadow-rest), inset 0 1px 0 rgb(255 255 255 / 0.24);
    font-size: 1.375rem;
    color: rgb(255 255 255 / 0.78);
    text-align: left;
    white-space: nowrap;
  }

  .mood strong {
    font-size: 1.875rem;
    font-weight: 600;
    letter-spacing: -0.024em;
    color: var(--white);
  }

  .mood:focus-visible {
    outline: var(--focus-ring) solid var(--white);
    outline-offset: 0.3125rem;
  }

  .mood-posters {
    position: absolute;
    left: 1.625rem;
    bottom: 1.5rem;
    display: flex;
    gap: 0.625rem;
  }

  .mood-posters img {
    width: 5.75rem;
    height: 8.625rem;
    border-radius: 0.625rem;
    object-fit: cover;
    box-shadow: 0 0.375rem 0.875rem rgb(0 0 0 / 0.4);
  }

  /* the wide choice first, the two others side by side under it */
  @media (max-width: 900px) {
    .tonight {
      grid-template: 'title others' auto 'choices choices' auto 'review review' auto / 1fr auto;
      padding-top: 9rem;
      gap: 2rem;
    }

    .choices {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      row-gap: 2.5rem;
    }

    .wide {
      grid-column: 1 / -1;
      order: -1;
    }

    .scene {
      height: auto;
      aspect-ratio: 408 / 456;
    }

    .wide .scene {
      aspect-ratio: 872 / 456;
    }

    .about {
      margin-top: 0.5rem;
      padding: 0 0.25rem;
    }

    .review {
      flex-wrap: wrap;
      justify-content: flex-start;
    }

    .verdicts .chip {
      min-height: 4.4rem;
    }
  }

  @media (max-width: 600px) {
    .tonight {
      grid-template: 'title' auto 'choices' auto 'others' auto 'review' auto / minmax(0, 1fr);
      padding-top: 8.5rem;
    }

    h1 {
      line-height: 1.1;
      font-size: 3.5rem;
      text-wrap: balance;
    }

    .choices {
      column-gap: 1.25rem;
    }

    .scene {
      --logo-w: 12rem;
      --logo-h: 6rem;
      --logo-type: 1.75rem;
    }

    .wide .scene {
      --logo-w: 20rem;
      --logo-h: 8rem;
      --logo-type: 3rem;
    }

    .name {
      padding: 1.25rem;
    }

    .facts {
      margin-top: 1.25rem;
    }

    .when {
      flex-wrap: wrap;
      gap: 0 1rem;
      white-space: normal;
    }

    .others {
      min-height: 5rem;
    }

    .lanes {
      padding-bottom: 10rem;
    }
  }
</style>
