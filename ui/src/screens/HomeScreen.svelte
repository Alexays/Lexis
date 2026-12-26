<script module lang="ts">
  import type { HomeResponse } from '../lib/types.ts';

  // Kept over a tab switch, as the tvOS shell keeps its home model: a return finds the rails as they were.
  let kept: HomeResponse | null = null;
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import { api, onIndexed } from '../lib/api.ts';
  import { formatDuration, formatEvidence, formatHomeReason } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    ApiVerdict,
    DetailResponse,
    EveningState,
    HomeReason,
    Lang,
    LaunchSurface,
    SagaPlace,
    TitleItem,
    TonightCard,
  } from '../lib/types.ts';
  import type { Light } from '../lib/light.ts';
  import Backdrop from '../components/Backdrop.svelte';
  import Hero from '../components/Hero.svelte';
  import Menu from '../components/Menu.svelte';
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
    onPlay: (titleId: number, fileId?: number, surface?: LaunchSurface) => void;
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
  let light = $state<Light | null>(null);
  // The lane the remote is in, -1 on the evening's proposal and under a pointer, which scrolls by itself.
  let lane = $state(-1);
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
      if (data.evening) evening = data.evening;
      kept = data.rows.length || data.queue.length ? data : null;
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

  function land(item: TitleItem) {
    heroItem = item;
    backdropId = item.id;
    void api
      .detail(item.id)
      .then((d) => {
        if (heroItem?.id === item.id) heroDetail = d;
      })
      .catch(() => {});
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
  });

  // What the evening proposes, one title at a time: what answers the questions asked outside the
  // core's hours, else the core's own picks, then the head of each reason it dealt.
  interface Pick {
    item: TitleItem;
    card?: TonightCard;
    why?: string;
    surface: LaunchSurface;
  }
  const ROLE_SURFACE = { safe_bet: 'tonight_safe', gamble: 'tonight_gamble', familiar: 'tonight_familiar' } as const;
  let asked = $state<TitleItem[] | null>(null);
  let evening = $state<Omit<EveningState, 'passes_left'>>({ window_minutes: null, mood: null });
  let picks = $derived.by((): Pick[] => {
    if (!home) return [];
    if (asked) return asked.map((item) => ({ item, surface: { surface: 'ask' } }));
    const trio = home.tonight;
    const dealt: Pick[] = [
      ...(trio?.cards ?? []).map((card): Pick => ({ item: card.item, card, surface: { surface: ROLE_SURFACE[card.role] } })),
      ...(trio?.more ?? []).map((item): Pick => ({ item, surface: { surface: 'tonight_more' } })),
    ];
    const seen = new Set([...home.queue.map((q) => q.item.id), ...dealt.map((p) => p.item.id)]);
    for (const row of home.rows) {
      const item = row.reason.type === 'watchlist' ? undefined : row.items.find((i) => !seen.has(i.id));
      if (!item) continue;
      seen.add(item.id);
      dealt.push({ item, why: formatHomeReason(row.reason, lang).title, surface: { surface: 'home_row', reason: row.reason } });
    }
    return dealt;
  });
  let turn = $state(0);
  let pick = $derived(picks.length > 0 ? picks[turn % picks.length] : null);
  $effect(() => {
    const item = lane < 0 ? pick?.item : null;
    if (item) untrack(() => selectHero(item));
  });

  // The next proposal at once; the core learns the refusal and deals another title in its place, met on a later turn.
  function passOn() {
    const refused = pick?.card?.item.id;
    turn++;
    if (refused === undefined || !home?.tonight?.passes_left) return;
    void api
      .deferTonight(refused)
      .then(({ trio }) => {
        if (home && trio?.cards.length) home = { ...home, tonight: trio };
      })
      .catch(() => {});
  }

  async function answer(change: Partial<typeof evening>) {
    evening = { ...evening, ...change };
    turn = 0;
    const { window_minutes, mood } = evening;
    try {
      const res = home?.tonight ? await api.setEvening({ window_minutes, mood }) : null;
      if (home && res?.trio?.cards.length) {
        home = { ...home, tonight: res.trio };
        asked = null;
      } else if (window_minutes || mood) {
        const filters = { max_minutes: window_minutes, kind: null, unseen: false, rewatch: false, decade: null, people: [], mood, tonight: false, text: '' };
        asked = (await api.askWith(filters)).items;
      } else {
        asked = null;
      }
    } catch {
      asked = [];
    }
  }

  const TIMES = [90, 120, 150, 180];
  let answers = $derived.by(() => {
    if (!home) return [];
    const mood = (key: string) => translate(lang, `mood.${key}`);
    const time = (m: number | null) => (m ? formatDuration(m * 60, lang) : translate(lang, 'evening.free'));
    return [
      {
        label: 'evening.mood',
        value: evening.mood ? mood(evening.mood) : translate(lang, 'evening.any'),
        items: [null, ...home.moods.map((m) => m.key)].map((key) => ({
          label: key ? mood(key) : translate(lang, 'evening.any'),
          checked: evening.mood === key,
          run: () => void answer({ mood: key }),
        })),
      },
      {
        label: 'evening.time',
        value: time(evening.window_minutes),
        items: [null, ...TIMES].map((m) => ({
          label: time(m),
          checked: evening.window_minutes === m,
          run: () => void answer({ window_minutes: m }),
        })),
      },
    ];
  });

  // An empty home while the first scan runs is read again once the scan indexes titles or ends.
  $effect(() => {
    if (loading || home?.scan_changes == null || home.rows.length || home.queue.length) return;
    return onIndexed(home.scan_changes, loadHome);
  });

  // only the detail of the title shown: a late answer for another title is never drawn under it
  let shown = $derived(heroDetail && heroDetail.item.id === heroItem?.id ? heroDetail : null);
  // the episode a series carries on with
  let lead = $derived.by(() => {
    const next = shown?.up_next;
    return next?.season && next.episode ? translate(lang, 'home.episodeLong', { season: next.season, episode: next.episode }) : '';
  });
  // when the proposal would end, were it started now
  let ends = $derived.by(() => {
    if (!shown || shown.item.id !== pick?.item.id) return '';
    const { up_next, detail } = shown;
    const secs = pick.card?.runtime_secs || (up_next ? up_next.runtime_secs - up_next.resume_position_secs : detail.runtime_secs - detail.resume_position_secs);
    if (!(secs > 0)) return '';
    const end = new Date(Date.now() + secs * 1000);
    const time = end.toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' });
    // a bedtime past midnight comes after an evening's hour
    const night = (m: number) => (m < 720 ? m + 1440 : m);
    const early = home?.tonight && !home.tonight.afternoon && night(end.getHours() * 60 + end.getMinutes()) <= night(home.tonight.bedtime_minutes);
    return translate(lang, early ? 'tonight.endsBefore' : 'tonight.ends', { time });
  });
  const ROLE = { safe_bet: 'tonight.safe', gamble: 'tonight.gamble', familiar: 'tonight.familiar' };
  let role = $derived(pick?.card ? translate(lang, ROLE[pick.card.role]) : '');
  let why = $derived(pick?.why ?? formatEvidence(shown?.evidence ?? null, lang));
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
  let resume = $derived(new Map(home?.queue.map((q) => [q.item.id, q])));

  // The moods close the head of the screen: under the list when the core deals one, else under what was started.
  let moodAt = $derived(Math.max(laid.map((l) => l.reason.type === 'watchlist' || !l.key.startsWith('home:row-')).lastIndexOf(true), 0));
  // each mood's card in its own colour, as a hue
  const HUES: Record<string, number> = { light: 42, gripping: 4, moving: 330, chills: 205, escape: 150, mind: 265, cosy: 24 };
</script>

<svelte:window onfocusin={onFocusIn} onwheel={() => (lane = -1)} ontouchmove={() => (lane = -1)} />

<div class="home-screen" bind:this={root} style:--ink={light?.ink} style:--light={light?.glow}>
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
    <Backdrop titleId={backdropId} bind:light />

    {#if pick}
      <section class="tonight" class:past={lane >= 0}>
        <div class="pick">
          <h2 class="t-title">{translate(lang, home.tonight ? (home.tonight.afternoon ? 'tonight.watchAfternoon' : 'tonight.watch') : 'tonight.watchNow')}</h2>
          <Hero {lang} item={pick.item} data={shown?.item.id === pick.item.id ? shown : null} />
          <div class="why">
            {#if role}<strong>{role}</strong>{/if}
            {#if heroDoor && !pick.why}
              <button type="button" class="door lit" data-focus-key="home:taste" onclick={onOpenTaste}>
                {translate(lang, 'evidence.vein', { leader: heroDoor })}
              </button>
            {:else if why}<span>{why}</span>{/if}
            {#if ends}<span>{ends}</span>{/if}
          </div>
          <div class="actions" data-focus-section="head">
            <button
              type="button"
              class="btn glass answer"
              data-focus-key="home:play"
              onclick={() => pick && onPlay(pick.item.id, pick.card?.resume_file_id ?? shown?.up_next?.file_id ?? undefined, pick.surface)}
            >
              <svg viewBox="0 0 24 24" aria-hidden="true"><path class="solid" d="M8 5.2v13.6L19 12z" /></svg>
              {translate(lang, 'detail.play')}
            </button>
            {#if picks.length > 1}
              <button type="button" class="btn glass" data-focus-key="home:other" onclick={passOn}>{translate(lang, 'tonight.other')}</button>
            {/if}
            <button type="button" class="btn glass" data-focus-key="home:details" onclick={() => pick && onOpenTitle(pick.item.id, pick.surface)}>
              {translate(lang, 'tonight.details')}
            </button>
          </div>
        </div>
        {@render side()}
      </section>
    {:else}
      <section class="tonight" class:past={lane >= 0}>
        <div class="pick"><h2 class="t-title">{translate(lang, asked ? 'evening.none' : 'home.emptyTitle')}</h2></div>
        {@render side()}
      </section>
    {/if}

    {#if lane >= 0 && heroItem}
      <!-- held over the lane the remote is in; the lanes passed leave it the room -->
      <section class="hero">
        <Hero {lang} item={heroItem} data={shown} {lead} />
        <p class="overview">{(lead && shown?.up_next?.summary) || (shown?.detail.overview ?? '')}</p>
      </section>
    {/if}

    <div class="lanes">
      {#each laid as l, i (i)}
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

<!-- the evening's questions, under yesterday's one: what did you make of it -->
{#snippet side()}
  <aside>
    {#if home && home.review.length > 0}
      {@const rev = home.review[0]}
      <div class="review glass-panel">
        <strong>{translate(lang, 'review.line', { title: rev.name })}</strong>
        <div class="verdicts" data-focus-section>
          {#each [['loved', 'review.loved'], ['up', 'review.up'], ['down', 'review.down'], [null, 'review.later']] as const as [verdict, key] (key)}
            <button type="button" class="chip" onclick={() => answerReview(rev.id, verdict)}>{translate(lang, key)}</button>
          {/each}
        </div>
      </div>
    {/if}
    <div class="questions glass-panel" data-focus-section>
      {#each answers as q (q.label)}
        <Menu label={translate(lang, q.label)} trigger="question lit" items={q.items}>
          <span>{translate(lang, q.label)}</span>
          <strong>{q.value}<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M9 6l6 6-6 6" /></svg></strong>
        </Menu>
      {/each}
    </div>
  </aside>
{/snippet}

<style>
  .home-screen {
    /* where the lane under the remote stands, its cards one header lower */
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

  svg {
    width: 1.75rem;
    height: 1.75rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .solid {
    fill: currentColor;
  }

  /* the first screen, the head of what was started showing at its foot */
  .tonight {
    height: calc(100vh - 7.5rem);
    min-height: 40rem;
    padding: 0 var(--gutter) 2.5rem;
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: var(--s64);
  }

  .tonight :global(button) {
    scroll-margin-top: 90vh;
  }

  .pick {
    flex: 1;
    min-width: 0;
    max-width: 62rem;
  }

  .pick > h2 {
    margin: 0 0 1.5rem;
    font-size: 3.25rem;
    letter-spacing: -0.034em;
  }

  .why {
    margin-top: 1.25rem;
    min-height: 6.825rem;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    justify-content: flex-end;
    font-size: 1.625rem;
    line-height: 1.4;
    color: var(--text-secondary);
  }

  .why strong {
    font-weight: 600;
    color: var(--white);
  }

  .door {
    margin-left: -1rem;
    padding: 0 1rem;
    border-radius: var(--radius-pill);
    font-size: inherit;
  }

  .actions {
    margin-top: 2.25rem;
    display: flex;
    gap: 1rem;
  }

  .actions .btn {
    min-height: 4.875rem;
    padding: 0 2.25rem;
    font-size: 1.6875rem;
    font-weight: 600;
  }

  aside {
    flex: none;
    width: 31.25rem;
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
  }

  .review {
    padding: 1.625rem 1.75rem;
  }

  .review strong {
    display: block;
    font-size: 1.5625rem;
    font-weight: 600;
    line-height: 1.3;
  }

  .verdicts {
    margin-top: 1.25rem;
    display: flex;
    flex-wrap: wrap;
    gap: 0.625rem;
  }

  .verdicts .chip {
    padding: 0.75rem 1.25rem;
    font-size: 1.375rem;
  }

  .questions {
    padding: 0.75rem;
  }

  .questions :global(.question) {
    display: flex;
    justify-content: space-between;
    align-items: center;
    width: 100%;
    height: 4.875rem;
    padding: 0 1.375rem;
    border-radius: 1.25rem;
    font-size: 1.5625rem;
    color: var(--text-secondary);
  }

  .questions strong {
    display: flex;
    align-items: center;
    gap: 0.625rem;
    font-weight: 600;
    color: var(--white);
  }

  .questions :global(.question:is(:focus-visible, :hover) strong) {
    color: inherit;
  }

  .questions svg {
    width: 1.375rem;
    height: 1.375rem;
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
    animation: rise 300ms var(--ease-calm);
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

  .tonight,
  .lane {
    transition: opacity 200ms ease-out;
  }

  .past {
    opacity: 0;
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

  /* one column: the proposal, then its questions side by side */
  @media (max-width: 900px) {
    .tonight {
      height: auto;
      min-height: calc(100vh - 12rem);
      padding-top: 42vh;
      flex-direction: column;
      align-items: stretch;
      justify-content: flex-end;
      gap: var(--s40);
    }

    .pick {
      flex: none;
      max-width: none;
    }

    aside {
      width: auto;
    }

    .questions {
      display: flex;
    }

    .questions :global(.question) {
      flex: 1;
      flex-direction: column;
      align-items: flex-start;
      justify-content: center;
      gap: 0.375rem;
      height: 6.25rem;
      font-size: 1.375rem;
    }

    .questions svg {
      display: none;
    }
  }

  @media (max-width: 600px) {
    .pick {
      text-align: center;
    }

    .pick > h2 {
      font-size: 2.25rem;
      margin-bottom: 0.5rem;
    }

    .why {
      align-items: center;
    }

    .actions {
      flex-wrap: wrap;
    }

    .actions .btn {
      flex: 1;
    }

    .actions .btn:first-child {
      flex: 1 0 100%;
    }

    .lanes {
      padding-bottom: 10rem;
    }
  }
</style>
