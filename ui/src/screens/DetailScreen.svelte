<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { api } from '../lib/api.ts';
  import { railStops, screenRead } from '../lib/focus.ts';
  import { formatDuration, formatEpisodeCode, formatEpisodeHeading, formatEvidence, formatFileSize, formatTimecode, mediaBadges } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import { picture } from '../lib/picture.ts';
  import { spoilers, still } from '../lib/spoilers.svelte.ts';
  import { defer } from '../lib/tonight.ts';
  import { Behind } from '../lib/behind.svelte.ts';
  import type { ApiVerdict, DetailResponse, EpisodeRef, Lang, LaunchSurface, TitleItem, TitleMedia } from '../lib/types.ts';
  import Hero from '../components/Hero.svelte';
  import Icon, { type IconName } from '../components/Icon.svelte';
  import Menu, { type MenuItem } from '../components/Menu.svelte';
  import PosterRow from '../components/PosterRow.svelte';
  import Scores from '../components/Scores.svelte';

  interface Props {
    lang: Lang;
    titleId: number;
    /** The host's changes count a write answered: a title read before it is read again. */
    changes?: number;
    /** The host's changes count once a write of this page is in it, whatever came of it. */
    onChanged: (changes: number) => void;
    originSurface?: LaunchSurface;
    onPlay: (titleId: number, fileId?: number, surface?: LaunchSurface, startMs?: number) => void;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    onOpenPerson: (personName: string) => void;
    onTrailer: (titleId: number) => void;
    /** Brings the words of the page in, the first time it has them. */
    arrives?: (head: HTMLElement) => void;
    behind?: Behind;
  }

  let { lang, titleId, changes = 0, onChanged, originSurface, onPlay, onOpenTitle, onOpenPerson, onTrailer, arrives, behind = new Behind() }: Props = $props();

  let data = $state<DetailResponse | null>(null);
  let episodes = $state<EpisodeRef[]>([]);
  let Recap = $state.raw<typeof import('../components/Recap.svelte').default>();
  let saga = $state<TitleItem[]>([]);
  // a film's same genre and same people, after its closest in kind
  let alike = $state<TitleItem[]>([]);
  let loading = $state(true);
  let error = $state('');
  let pickedSeason = $state<number | null>(null);
  let chosenFile = $state<number | null>(null);
  // the episode the remote is on
  let heldEpisode = $state<EpisodeRef | null>(null);
  let deferred = $state(false);
  let reader = $state<HTMLDialogElement>();

  // One screen per title: a read again after a change keeps the season and focus the viewer is on.
  async function loadDetail(id: number) {
    const first = !data;
    error = '';
    try {
      const res = await api.detail(id);
      if (id !== titleId) return;
      if (first && res.item.kind === 'movie') {
        const more = (rail: 'genre' | 'cast' | 'saga') => api.detailMore(id, rail).then((r) => r.items, () => []);
        void Promise.all([more('saga'), more('genre'), more('cast')]).then(([s, g, c]) => {
          if (titleId !== id) return;
          saga = s;
          alike = [...g, ...c];
        });
      }
      episodes = res.episodes;
      if (res.item.kind === 'show' && episodes.length === 0) {
        episodes = (await api.episodes(id).catch(() => null))?.episodes ?? [];
      }
      // here before the page is drawn, which may open on it
      if (res.left_at && !Recap) Recap = await import('../components/Recap.svelte').then((m) => m.default, () => undefined);
      data = res;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      loading = false;
    }
  }

  // Each write is shown at once, then this page and those behind it say what the host holds: a write that failed on
  // the server can be kept here all the same.
  async function write(patch: Partial<DetailResponse['detail']>, send: () => Promise<unknown>) {
    if (!data) return;
    data.detail = { ...data.detail, ...patch };
    await send().catch(() => {});
    await loadDetail(titleId);
    onChanged(data.changes);
  }

  // two answers are asked: a title loved is a title liked
  const given = (v: ApiVerdict | null) => (v === 'loved' ? 'up' : v);

  function setVerdict(v: ApiVerdict) {
    if (!data) return;
    const next = given(data.detail.verdict) === v ? null : v;
    const id = data.item.id;
    void write({ verdict: next }, () => api.setVerdict(id, next));
  }

  function setAside() {
    if (!data || deferred) return;
    const id = data.item.id;
    deferred = true;
    void write({}, async () => {
      deferred = await defer(id).then((r) => r.done, () => false);
    });
  }

  $effect(() => {
    if (!data || changes > data.changes) untrack(() => void loadDetail(titleId));
  });

  // The ratings and the faces are asked for on the first open: the title is read again as
  // the host settles work, until nothing is out.
  $effect(() => {
    if (!data?.pending) return;
    let live = true;
    void api.changes(data.changes).then(() => void (live && loadDetail(titleId)), () => {});
    return () => {
      live = false;
    };
  });

  // The closest in kind first, then the same genre, then the same people, each once and none of the saga.
  let related = $derived.by(() => {
    const seen = new Set(saga.map((i) => i.id));
    return [...(data?.similar ?? []), ...alike].filter((i) => !seen.has(i.id) && seen.add(i.id));
  });

  let seasons = $derived(Array.from(new Set(episodes.map((e) => e.season ?? 0))).sort((a, b) => (a || 1e9) - (b || 1e9)));
  let shownSeason = $derived(pickedSeason ?? data?.up_next?.season ?? seasons[0] ?? 0);
  let seasonEpisodes = $derived(episodes.filter((e) => (e.season ?? 0) === shownSeason));
  // where a season is taken up: the episode up next, else the first not seen
  let seasonStart = $derived((seasonEpisodes.find((e) => e.file_id === data?.up_next?.file_id) ?? seasonEpisodes.find((e) => !e.watched))?.file_id);

  let upNext = $derived(data?.up_next ?? null);
  let startFile = $derived(
    data ? (upNext?.file_id ?? chosenFile ?? data.detail.resume_file_id ?? data.item.first_file_id ?? null) : null,
  );
  let resumeAt = $derived(upNext ? upNext.resume_position_secs : (data?.detail.resume_position_secs ?? 0));
  let resumeOf = $derived(upNext ? upNext.resume_duration_secs : (data?.detail.resume_duration_secs ?? 0));
  let resuming = $derived(resumeAt > 0 && (upNext !== null || chosenFile === null || chosenFile === data?.detail.resume_file_id));
  let code = $derived(upNext ? formatEpisodeCode(upNext.season, upNext.episode, lang) : '');

  // What was seen before the episode up next: the whole season before when it opens a new one, else the last three.
  let recap = $derived.by(() => {
    const leftAt = data?.left_at;
    if (!Recap || !leftAt || !upNext?.episode) return null;
    const at = episodes.findIndex((e) => e.file_id === upNext.file_id);
    const told = episodes.slice(0, Math.max(0, at)).filter((e) => e.watched && e.season && e.title && e.summary);
    const last = told.at(-1);
    if (!last) return null;
    const whole = episodes[at - 1].season !== upNext.season;
    return { leftAt, whole, seen: whole ? told.filter((e) => e.season === last.season) : told.slice(-3), next: upNext };
  });
  // It shows by itself on a series left for a while, until it is closed (0), or once asked for. It is asked for by the
  // time the series was left at: an episode played since moves that, and closes it.
  const LEFT_FOR = 14 * 86_400;
  let asked = $state<number | null>(null);
  let recapping = $derived(!!recap && (asked === null ? Date.now() / 1000 - recap.leftAt >= LEFT_FOR : asked === recap.leftAt));
  let screen = $state<HTMLElement>();
  async function ask(at: number, focus: string) {
    asked = at;
    await tick();
    window.scrollTo({ top: 0, behavior: 'instant' });
    screen?.querySelector<HTMLElement>(focus)?.focus({ preventScroll: true });
  }
  // back from a recap asked for is the title's page
  $effect(() => {
    if (!asked || !recapping) return;
    const back = (e: Event) => {
      e.preventDefault();
      void ask(0, '[data-focus-key="detail:recap"]');
    };
    screen?.addEventListener('back', back);
    return () => screen?.removeEventListener('back', back);
  });

  // A page eight seconds on screen was read: not one under the player or another page, nor in an app left aside.
  let shown = $state(false);
  let aside = $state(document.hidden);
  let told = false;
  $effect(() => {
    const seen = new IntersectionObserver(([e]) => (shown = e.isIntersecting));
    seen.observe(screen!);
    return () => seen.disconnect();
  });
  $effect(() => {
    if (!shown || aside || told) return;
    const timer = setTimeout(() => {
      told = true;
      void api.recordInterest(titleId, 'detail_dwell').catch(() => {});
    }, 8000);
    return () => clearTimeout(timer);
  });

  // Why it is proposed. Its score is on the line above, and one episode seen is not a series seen.
  let why = $derived.by(() => {
    const said = data?.evidence;
    if (!said || said.kind === 'acclaimed' || (said.kind === 'rewatch' && data?.item.kind === 'show')) return '';
    return formatEvidence(said, lang);
  });

  const episodeName = (ep: EpisodeRef) => formatEpisodeHeading(ep, lang, spoilers.hide);

  let playLabel = $derived(
    resuming
      ? code
        ? translate(lang, 'detail.resumeEpisode', { episode: code })
        : translate(lang, 'detail.resume')
      : code
        ? translate(lang, 'detail.playEpisode', { episode: code })
        : translate(lang, 'detail.play'),
  );

  // An episode seen or started tells its own story; one not reached keeps it to itself while spoilers are hidden.
  let story = $derived(
    (heldEpisode && (!spoilers.hide || heldEpisode.watched || heldEpisode.resume_position_secs > 0) && heldEpisode.summary) || (data?.detail.overview ?? ''),
  );

  let shownMedia = $derived.by((): TitleMedia | null => {
    if (!data) return null;
    return data.detail.versions.find((v) => v.file_id === chosenFile)?.media ?? data.detail.media;
  });

  let people = $derived.by(() => {
    if (!data) return [];
    const d = data.detail;
    const seen = new Set<string>();
    return [
      ...d.directors.map((p) => ({ ...p, character: translate(lang, 'detail.roleDirector') })),
      ...d.cast,
      ...d.writers.map((p) => ({ ...p, character: translate(lang, 'detail.roleWriter') })),
      ...d.composers.map((p) => ({ ...p, character: translate(lang, 'detail.roleComposer') })),
    ]
      .filter((p) => !seen.has(p.name) && seen.add(p.name))
      .slice(0, 20);
  });

  // a line never starts on the dot
  const DOT = '\u00a0· ';

  // The details section in reading order: the people, the tone, then what the file holds.
  let facts = $derived.by(() => {
    if (!data) return [];
    const d = data.detail;
    const out: { icon: IconName; label: string; value: string }[] = [];
    const names = (list: { name: string }[]) => list.map((p) => p.name).join(', ');
    const fact = (icon: IconName, key: string, value: string) => {
      if (value) out.push({ icon, label: translate(lang, key), value });
    };
    fact('film', 'detail.directedBy', names(d.directors));
    fact('pen', 'detail.writing', names(d.writers));
    fact('note', 'detail.music', names(d.composers));
    fact(
      'spark',
      'detail.tone',
      d.tones
        .map((t) => translate(lang, `tone.${t}`))
        .map((w) => w[0].toUpperCase() + w.slice(1))
        .join(', '),
    );
    if (d.watched && d.plays > 1) fact('eye', 'detail.seen', translate(lang, 'detail.seenCount', { count: d.plays }));
    const m = shownMedia;
    if (m) {
      fact('screen', 'detail.video', mediaBadges(m).filter((b) => b !== 'Atmos' && !/^\d\.\d$/.test(b)).join(', '));
      const layout = m.audio_channels === 1 ? 'Mono' : m.audio_channels === 2 ? 'Stereo' : m.audio_channels > 2 ? `${m.audio_channels - 1}.1` : '';
      fact('sound', 'detail.sound', [m.atmos ? 'Dolby Atmos' : '', [m.audio_codec.toUpperCase(), layout].filter(Boolean).join(' ')].filter(Boolean).join(DOT));
      const language = new Intl.DisplayNames(lang, { type: 'language' });
      const languages = (codes: string[]) =>
        codes
          .filter((c) => c !== 'mul')
          .map((c) => {
            try {
              return language.of(c) ?? c;
            } catch {
              return c;
            }
          })
          .join(', ');
      fact('speech', 'detail.languages', languages(m.audio_languages));
      fact('captions', 'detail.subtitles', languages(m.subtitle_languages));
    }
    if (d.versions.length > 1) {
      fact('disk', 'detail.versions', d.versions.map((v) => versionLabel(v)).join('\n'));
    } else {
      fact('disk', 'detail.size', formatFileSize(d.versions[0]?.size_bytes ?? 0, lang));
    }
    return out;
  });

  function versionLabel(v: DetailResponse['detail']['versions'][number]): string {
    return [v.edition, ...mediaBadges(v.media), ...[formatFileSize(v.size_bytes, lang), formatDuration(v.runtime_secs, lang)].map((s) => s.replaceAll(' ', '\u00a0'))]
      .filter(Boolean)
      .join(DOT);
  }

  // Everything not done every time: the start of a title left off, the copy to play, the verdict, tonight.
  let moreItems = $derived.by((): MenuItem[] => {
    if (!data) return [];
    const d = data.detail;
    const id = data.item.id;
    const items: MenuItem[] = [];
    if (resuming && startFile !== null) {
      const file = startFile;
      items.push({ label: translate(lang, 'detail.playFromStart'), run: () => onPlay(id, file, playSurface, 0) });
    }
    if (d.versions.length > 1 && !upNext) {
      items.push({ label: translate(lang, 'detail.versions') });
      const current = chosenFile ?? d.resume_file_id ?? data.item.first_file_id;
      for (const v of d.versions) {
        items.push({ label: versionLabel(v), checked: v.file_id === current, run: () => (chosenFile = v.file_id) });
      }
    }
    items.push({ label: translate(lang, 'detail.groupVerdict') });
    for (const [v, key] of [
      ['up', 'detail.like'],
      ['down', 'detail.dislike'],
    ] as const) {
      items.push({ label: translate(lang, key), checked: given(d.verdict) === v, toggles: true, run: () => setVerdict(v) });
    }
    items.push({
      label: translate(lang, 'tonight.notTonight'),
      checked: deferred,
      toggles: true,
      run: setAside,
    });
    return items;
  });

  let playSurface = $derived<LaunchSurface>(originSurface ?? { surface: 'detail' });

  // A season opens where it is taken up, its rail standing as the remote finds it, its own name in sight.
  let seasonBar = $state<HTMLElement>();
  let episodeRail = $state<HTMLElement>();
  $effect(() => {
    void shownSeason;
    const current = seasonBar?.querySelector<HTMLElement>('[aria-current="true"]');
    if (seasonBar && current) seasonBar.scrollLeft = current.offsetLeft - (seasonBar.clientWidth - current.offsetWidth) / 2;
    const card = episodeRail?.querySelector<HTMLElement>('[aria-current="true"]');
    if (episodeRail) episodeRail.scrollLeft = card ? railStops(episodeRail)[[...episodeRail.children].indexOf(card)] : 0;
  });

  // The picture steps back once the sections, brought up by the remote or the scroll, are read over it.
  let below = $state<HTMLElement>();
  // the sections under the first screen come once it is drawn
  let settled = $state(false);
  $effect(() => {
    if (!data || settled) return;
    const idle = requestIdleCallback(() => (settled = true), { timeout: 500 });
    return () => cancelIdleCallback(idle);
  });
  $effect(() => {
    if (!below) return;
    const seen = new IntersectionObserver(([e]) => (behind.dim = e.isIntersecting), { rootMargin: '0px 0px -25% 0px' });
    seen.observe(below);
    return () => seen.disconnect();
  });
</script>

<svelte:document onvisibilitychange={() => (aside = document.hidden)} />

<div class="detail-screen" use:screenRead={loading} bind:this={screen}>
  {#if !data}
    <section class="head">
      <div class="words">
        {#if loading}
          <p class="sr" role="status">{translate(lang, 'common.loading')}</p>
        {:else}
          <p class="error">{error || translate(lang, 'common.empty')}</p>
          <div class="actions">
            <button type="button" class="play lit answer" onclick={() => loadDetail(titleId)}>{translate(lang, 'common.retry')}</button>
          </div>
        {/if}
      </div>
    </section>
  {:else if Recap && recap && recapping}
    <Recap
      {lang}
      item={data.item}
      {...recap}
      onPlay={() => onPlay(titleId, recap.next.file_id, playSurface)}
      onAll={() => ask(0, '.episode[aria-current="true"]')}
    />
  {:else}
    {@const film = data.item.kind === 'movie'}
    <section class="head" class:film {@attach arrives}>
      <div class="words">
        <Hero {lang} item={data.item} {data} media={shownMedia} />
        {#if why}<p class="why">{why}</p>{/if}
        <div class="story">
          {#if story}
            <!-- a few lines, and a press for the whole -->
            <button type="button" class="overview" onclick={() => reader?.showModal()}><span>{story}</span></button>
          {/if}
          <!-- read whole as tvOS's reader: back closes it, select has nothing to press; a click closes it too -->
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <dialog class="reader" bind:this={reader} aria-label={data.item.name} onclick={() => reader?.close()}>
            {#if heldEpisode && story !== data.detail.overview}
              <h2 class="t-title">{episodeName(heldEpisode)}</h2>
              <p>{story}</p>
            {/if}
            <h2 class="t-title">{data.item.name}</h2>
            <p>{data.detail.overview}</p>
          </dialog>
        </div>
        {#if film && data.detail.cast.length > 0}
          <p class="starring">{data.detail.cast.slice(0, 3).map((p) => p.name).join(', ')}</p>
        {/if}

        <div class="actions" class:copies={data.detail.versions.length > 1} data-focus-section="head">
          {#if startFile !== null}
            {@const file = startFile}
            <!-- svelte-ignore a11y_autofocus -->
            <button
              type="button"
              class="play lit answer"
              autofocus
              data-focus-key="detail:play"
              aria-label={resuming ? `${playLabel}, ${formatTimecode(resumeAt)}` : playLabel}
              onclick={() => data && onPlay(data.item.id, file, playSurface)}
            >
              <Icon name="play" />
              <span class="play-label">{playLabel}</span>
              {#if resuming && resumeOf > 0}
                <span class="played"><span style:width={`${Math.min(1, resumeAt / resumeOf) * 100}%`}></span></span>
                <span class="left">{translate(lang, 'detail.remaining', { time: formatDuration(resumeOf - resumeAt, lang) })}</span>
              {/if}
            </button>
          {/if}
          {#if recap?.whole}
            {@const at = recap.leftAt}
            <button type="button" class="act lit recall" data-focus-key="detail:recap" onclick={() => ask(at, '[data-focus-key="recap:play"]')}>
              <Icon name="clock" />
              <span class="name">{translate(lang, 'recap.title')}</span>
            </button>
          {/if}
          {#if data.trailer}
            <button
              type="button"
              class="act lit"
              data-focus-key="detail:trailer"
              aria-label={translate(lang, 'detail.trailer')}
              onclick={() => onTrailer(titleId)}
            >
              <Icon name="trailer" />
              <span class="name">{translate(lang, 'detail.trailer')}</span>
            </button>
          {/if}
          <button
            type="button"
            class="act lit"
            class:on={data.detail.in_watchlist}
            data-focus-key="detail:list"
            aria-label={translate(lang, data.detail.in_watchlist ? 'detail.inList' : 'detail.addToList')}
            onclick={() => {
              if (!data) return;
              const next = !data.detail.in_watchlist;
              const id = data.item.id;
              void write({ in_watchlist: next }, () => api.setWatchlist(id, next));
            }}
          >
            <Icon name={data.detail.in_watchlist ? 'check' : 'plus'} />
            <span class="name">{translate(lang, 'nav.watchlist')}</span>
          </button>
          <button
            type="button"
            class="act lit"
            class:on={data.detail.watched}
            data-focus-key="detail:watched"
            aria-label={translate(lang, data.detail.watched ? 'detail.seen' : 'detail.markWatched')}
            onclick={() => {
              if (!data) return;
              const next = !data.detail.watched;
              const id = data.item.id;
              void write({ watched: next }, () => api.markWatched(id, next));
            }}
          >
            <Icon name={data.detail.watched ? 'check' : 'eye'} />
            <!-- as wide as either word: the button beside it stays where it is -->
            <span class="name state">
              <span class:off={data.detail.watched}>{translate(lang, 'detail.unseen')}</span>
              <span class:off={!data.detail.watched}>{translate(lang, 'detail.seen')}</span>
            </span>
          </button>
          <Menu label={translate(lang, 'detail.more')} trigger="act lit" focusKey="detail:more" items={moreItems}>
            <Icon name="more" />
            <span class="name">{translate(lang, 'detail.more')}</span>
          </Menu>
        </div>
      </div>

      {#if seasons.length > 1}
        <div class="seasons glass-panel" data-focus-section="current" bind:this={seasonBar}>
          {#each seasons as s (s)}
            <button
              type="button"
              class="season lit"
              aria-current={s === shownSeason}
              onfocus={() => (pickedSeason = s)}
              onclick={() => (pickedSeason = s)}
            >
              {s === 0 ? translate(lang, 'detail.specials') : translate(lang, 'detail.season', { number: s })}
            </button>
          {/each}
        </div>
      {/if}
      {#if episodes.length > 0}
        {#key shownSeason}
          <div class="rail episodes" role="group" aria-label={translate(lang, 'detail.sectionEpisodes')} data-rail data-focus-section="current" bind:this={episodeRail}>
            {#each seasonEpisodes as ep (ep.file_id)}
              <button
                type="button"
                class="episode"
                class:watched={ep.watched}
                aria-current={ep.file_id === seasonStart}
                onfocus={() => (heldEpisode = ep)}
                onclick={() => data && onPlay(data.item.id, ep.file_id, playSurface)}
              >
                <span class="still highlight leans">
                  <span class="plate late" aria-hidden="true">{ep.episode ?? ''}</span>
                  <img use:picture={[still(ep)]} alt="" loading="lazy" />
                  {#if ep.watched}
                    <span class="seen" role="img" aria-label={translate(lang, 'detail.seen')}><Icon name="check" /></span>
                  {/if}
                  {#if ep.resume_position_secs > 0 && ep.resume_duration_secs > 0}
                    <span class="progress"><span style:width={`${Math.min(1, ep.resume_position_secs / ep.resume_duration_secs) * 100}%`}></span></span>
                  {/if}
                </span>
                <span class="heading">{episodeName(ep)}</span>
                <span class="length t-tabular">{formatDuration(ep.runtime_secs, lang)}</span>
              </button>
            {/each}
          </div>
        {/key}
      {/if}
    </section>

    {#if settled}
      <div class="below" bind:this={below}>
        {#if people.length > 0}
          <section>
            <h2 class="t-row-title">{translate(lang, 'detail.sectionCast')}</h2>
            <div class="rail faces" data-rail data-focus-section>
              {#each people as person, i (i)}
                <button type="button" class="face" onclick={() => onOpenPerson(person.name)}>
                  <span class="disc highlight leans">
                    <span class="initials" aria-hidden="true">{person.name.split(/\s+/).slice(0, 2).map((w) => w[0]).join('').toUpperCase()}</span>
                    {#if person.person_id}
                      <img use:picture={[api.artworkUrl('face', person.person_id)]} alt="" loading="lazy" />
                    {/if}
                  </span>
                  <span class="who">{person.name}</span>
                  {#if person.character}<span class="role">{person.character}</span>{/if}
                </button>
              {/each}
            </div>
          </section>
        {/if}
        {#each [['saga', 'detail.sectionSaga', saga], ['similar', 'detail.sectionSimilar', related]] as const as [key, title, items] (key)}
          {#if items.length > 0}
            <PosterRow
              title={translate(lang, title)}
              {items}
              {lang}
              focusPrefix={`detail:${key}`}
              onOpen={(item) => onOpenTitle(item.id, { surface: 'detail' })}
            />
          {/if}
        {/each}
        {#if facts.length > 0}
          <section>
            <h2 class="t-row-title">{translate(lang, 'detail.sectionInfo')}</h2>
            <!-- nothing to press, but the remote has to reach it to bring it into sight -->
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <div class="info" tabindex="0">
              <Scores {lang} detail={data.detail} panel />
              <dl class="facts">
                {#each facts as f (f.label)}
                  <div>
                    <dt><Icon name={f.icon} />{f.label}</dt>
                    <dd>{f.value}</dd>
                  </div>
                {/each}
              </dl>
            </div>
          </section>
        {/if}
      </div>
    {/if}
  {/if}
</div>

<style>
  .detail-screen {
    position: relative;
    min-height: 100vh;
    padding-bottom: var(--s64);
  }

  .sr {
    position: absolute;
    clip-path: inset(50%);
  }

  /* the first screen, its words at the foot */
  .head {
    min-height: 100vh;
    padding: var(--overscan) 0;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
  }

  /* back on it from the sections, the remote brings it whole */
  .head :global(button:not(dialog *)) {
    scroll-margin-top: 90vh;
  }

  .film {
    padding-bottom: 6.5rem;
  }

  .words {
    padding: 0 var(--gutter);
  }

  .why {
    margin: 1.125rem 0 0;
    font-size: 1.625rem;
    font-weight: 600;
    color: var(--text);
    text-wrap: pretty;
  }

  .story {
    margin-top: 1.125rem;
    font-size: 1.625rem;
    line-height: 1.46;
  }

  /* an episode's words take the room of the show's */
  .head:not(.film) .story {
    height: 2lh;
  }

  .overview {
    --press: 0.98;
    margin: -0.5rem -1rem;
    padding: 0.5rem 1rem;
    max-width: 56rem;
    border-radius: var(--radius-poster);
    font-size: inherit;
    line-height: inherit;
    text-align: left;
    color: var(--text-secondary);
    outline: none;
    transition: background-color var(--dur-focus) ease-out, scale var(--dur-focus) ease-out;
  }

  .overview span {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    text-wrap: pretty;
  }

  .film .overview span {
    -webkit-line-clamp: 3;
    line-clamp: 3;
  }

  .overview:hover {
    background: var(--glass-control);
  }

  .overview:focus-visible {
    background: var(--lit);
    color: var(--on-white);
  }

  .starring {
    margin: 1.25rem 0 0;
    font-size: 1.5rem;
    color: var(--text-secondary);
  }

  /* fixed and over the buttons by itself: closed, it is out of the top layer while it fades */
  .reader {
    position: fixed;
    inset: 0;
    z-index: 60;
    width: 100vw;
    max-width: none;
    height: 100vh;
    max-height: none;
    margin: 0;
    padding: calc(var(--overscan) + var(--s64)) max(var(--gutter), calc((100vw - 75rem) / 2));
    border: none;
    background: rgb(var(--ink) / 0.94);
    color: var(--text);
    font-size: var(--type-body);
    line-height: 2.5rem;
    transition: opacity var(--dur-overlay-out) ease-out, display var(--dur-overlay-out) allow-discrete;
  }

  .reader:not([open]) {
    opacity: 0;
    pointer-events: none;
  }

  @starting-style {
    .reader[open] {
      opacity: 0;
    }
  }

  .reader[open] > * {
    animation: rise var(--dur-open) var(--ease-calm);
  }

  .reader::backdrop {
    background: transparent;
  }

  .reader h2 {
    margin: 0 0 var(--s24);
  }

  /* tvOS spaces the 34 point lines 6 apart under each line, so the first one has no leading above it */
  .reader p {
    margin: calc((2.125rem - 2.5rem) / 2) 0 0;
  }

  .error {
    margin: 0;
    font-size: var(--type-body);
    color: var(--error);
  }

  .actions {
    --icon: 1.75rem;
    margin-top: 2.25rem;
    display: flex;
    gap: 1rem;
  }

  .play,
  .actions :global(.act) {
    flex: none;
    height: 4.875rem;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 1rem;
    padding: 0 2.25rem;
    border-radius: var(--radius-pill);
    background: var(--glass);
    box-shadow: var(--glass-drop), var(--glass-edge);
    font-size: 1.6875rem;
    font-weight: 600;
    letter-spacing: -0.018em;
    color: var(--text);
    white-space: nowrap;
  }

  .actions :global(.act) {
    padding: 0 1.75rem;
    font-size: 1.5rem;
    font-weight: 550;
  }

  .played {
    position: relative;
    width: 6rem;
    height: 0.375rem;
    border-radius: 0.1875rem;
    overflow: hidden;
  }

  .played::before {
    content: '';
    position: absolute;
    inset: 0;
    background: currentColor;
    opacity: 0.26;
  }

  .played span {
    position: relative;
    display: block;
    height: 100%;
    border-radius: inherit;
    background: currentColor;
  }

  .left {
    font-size: 1.4375rem;
    font-weight: 500;
    opacity: 0.7;
  }

  /* its menu reads each copy on a line or two */
  .copies {
    --menu-w: 40rem;
  }

  .state {
    display: grid;
    justify-items: center;
  }

  .state > * {
    grid-area: 1 / 1;
  }

  .off {
    visibility: hidden;
  }

  .actions :global(.act:is(.on, [aria-expanded='true'])) {
    background: rgb(255 255 255 / 0.26);
  }

  .seasons {
    align-self: flex-start;
    flex: none;
    position: relative;
    margin: 2.75rem var(--gutter) 0;
    max-width: calc(100% - 2 * var(--gutter));
    padding: 0.375rem;
    display: flex;
    border-radius: var(--radius-pill);
    overflow-x: auto;
    scrollbar-width: none;
  }

  .season {
    flex: none;
    height: 3rem;
    padding: 0 1.5rem;
    border-radius: var(--radius-pill);
    font-size: 1.4375rem;
    font-weight: 500;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .season[aria-current='true'] {
    background: rgb(255 255 255 / 0.18);
    box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.3);
    color: var(--white);
  }

  /* one segment of a control: it fills, and does not grow over its neighbours */
  .season:not(#_):not(#_) {
    transform: none;
  }

  .rail {
    position: relative;
    display: flex;
    gap: 1.375rem;
    overflow-x: auto;
    /* it cuts what leaves it: room for a picture lifted, ringed and leaning */
    margin-top: -0.25rem;
    padding: 1.75rem var(--gutter) 1.5rem;
    scroll-padding-inline: var(--gutter);
    scrollbar-width: none;
  }

  .episodes {
    flex: none;
    margin-top: 0.625rem;
    padding-bottom: 0;
    animation: appear var(--dur-overlay-out) ease-out;
  }

  .words + .episodes {
    margin-top: 1.25rem;
  }

  .episode {
    flex: none;
    width: 24.875rem;
    text-align: left;
    outline: none;
  }

  .still {
    position: relative;
    height: 14rem;
    display: grid;
    place-items: center;
    border-radius: var(--radius-card);
    overflow: hidden;
    background: var(--bg-2);
    box-shadow: var(--shadow-rest);
  }

  .still img,
  .disc img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .watched .still img {
    filter: brightness(0.5);
  }

  .seen {
    --icon: 1.25rem;
    position: absolute;
    top: 0.875rem;
    right: 0.875rem;
    width: 2.25rem;
    height: 2.25rem;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--white);
    color: var(--on-white);
  }

  .plate {
    font-size: 4rem;
    font-weight: 700;
    color: var(--text-muted);
  }

  .progress {
    position: absolute;
    left: 1rem;
    right: 1rem;
    bottom: 1rem;
    height: 0.375rem;
    border-radius: 0.1875rem;
    background: rgb(255 255 255 / 0.3);
    overflow: hidden;
  }

  .progress span {
    display: block;
    height: 100%;
    background: var(--white);
  }

  .heading,
  .length {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .heading {
    margin-top: 1.125rem;
    font-size: 1.5625rem;
    font-weight: 600;
    letter-spacing: -0.018em;
    color: var(--text);
  }

  .length {
    margin-top: 0.25rem;
    min-height: 1lh;
    font-size: 1.375rem;
    color: var(--text-muted);
  }

  .below {
    /* where a section's cards stand once the remote is on them */
    --cards-top: 12rem;
    padding-top: var(--s40);
    display: flex;
    flex-direction: column;
    gap: var(--s24);
  }

  /* a card with these margins is as tall as the screen: brought into view, its section lands on its place */
  .below :global(.rail > *) {
    scroll-margin: var(--cards-top) 0 calc(100vh - var(--cards-top) - var(--poster-h));
  }

  .below h2 {
    height: 2.25rem;
    margin: 0;
    padding: 0 var(--gutter);
  }

  .face {
    flex: none;
    width: 11.25rem;
    height: var(--poster-h);
    display: flex;
    flex-direction: column;
    text-align: center;
    font-size: 1.375rem;
    outline: none;
  }

  .disc {
    position: relative;
    flex: none;
    height: 11.25rem;
    margin-bottom: 1rem;
    display: grid;
    place-items: center;
    border-radius: 50%;
    overflow: hidden;
    background: var(--bg-2);
    box-shadow: var(--shadow-rest);
  }

  .initials {
    font-size: 2.75rem;
    font-weight: 700;
    color: var(--text-muted);
  }

  .who,
  .role {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .who {
    font-weight: 600;
    color: var(--text);
  }

  .role {
    margin-top: 0.25rem;
    font-size: 1.25rem;
    color: var(--text-muted);
  }

  /* on the page itself, a pane of light under it while the remote reads it */
  .info {
    --pad: 1.75rem;
    margin: 0 calc(var(--gutter) - var(--pad));
    padding: var(--pad);
    border-radius: var(--radius-panel);
    scroll-margin-block: var(--overscan);
    outline: none;
    transition: background-color var(--dur-overlay-out) ease-out;
  }

  .info:focus-visible {
    background: rgb(255 255 255 / 0.08);
  }

  .facts {
    margin: 0;
    display: grid;
    grid-template-columns: repeat(5, auto);
    gap: 2.25rem var(--s40);
    justify-content: space-between;
  }

  .facts dt {
    display: flex;
    align-items: center;
    gap: 0.625rem;
    font-size: 1.3125rem;
    color: var(--text-muted);
  }

  .facts dd {
    margin: 0.5rem 0 0;
    font-size: 1.5625rem;
    font-weight: 550;
    line-height: 1.35;
    white-space: pre-line;
  }

  /* one column under the picture, at the thumb's size */
  @media (max-width: 900px) {
    .actions {
      flex-wrap: wrap;
    }

    .season {
      height: 4.5rem;
    }

    .facts {
      grid-template-columns: repeat(2, 1fr);
    }
  }

  /* a phone held sideways: its words may fill the screen up to the way back */
  @media (max-height: 500px) {
    .head {
      padding-top: var(--nav-height);
    }
  }

  @media (max-width: 600px) {
    .detail-screen {
      padding-bottom: var(--level-foot);
    }

    .head {
      padding-top: 34vh;
      padding-bottom: max(3rem, var(--inset-bottom));
    }

    .head:not(.film) .story {
      height: 3lh;
    }

    .why,
    .overview,
    .starring {
      text-align: center;
    }

    .overview span,
    .film .overview span {
      -webkit-line-clamp: 3;
      line-clamp: 3;
    }

    .actions {
      justify-content: center;
    }

    .play {
      flex: 1 0 100%;
      height: 5.25rem;
    }

    /* its name under each */
    .actions :global(.act) {
      flex: 1;
      height: 6.5rem;
      flex-direction: column;
      gap: 0.5rem;
      padding: 0 0.5rem;
      border-radius: var(--radius-card);
      font-size: 1.25rem;
    }

    /* five names are wider than the screen: this one has a line of its own */
    .actions .recall {
      flex: 1 0 100%;
      height: 4.875rem;
      flex-direction: row;
      gap: 1rem;
      border-radius: var(--radius-pill);
      font-size: 1.5rem;
    }

    .seasons {
      margin-top: 1.5rem;
    }

    .facts {
      grid-template-columns: 1fr;
      gap: 1.5rem;
    }
  }
</style>
