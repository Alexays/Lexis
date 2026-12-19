<script lang="ts">
  import { tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { restoreFocus } from '../lib/focus.ts';
  import { formatDuration, formatEpisodeCode, formatFileSize, formatTimecode, mediaBadges } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { ApiVerdict, DetailResponse, EpisodeRef, Lang, LaunchSurface, TitleItem, TitleMedia } from '../lib/types.ts';
  import Menu, { type MenuItem } from '../components/Menu.svelte';
  import PosterCard from '../components/PosterCard.svelte';

  interface Props {
    lang: Lang;
    titleId: number;
    originSurface?: LaunchSurface;
    onPlay: (titleId: number, fileId?: number, surface?: LaunchSurface, fromStart?: boolean) => void;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    onOpenPerson: (personId: number | undefined, personName: string) => void;
  }

  let { lang, titleId, originSurface, onPlay, onOpenTitle, onOpenPerson }: Props = $props();

  type Section = 'episodes' | 'cast' | 'saga' | 'similar' | 'info';

  let data = $state<DetailResponse | null>(null);
  let episodes = $state<EpisodeRef[]>([]);
  let saga = $state<TitleItem[]>([]);
  // a film's same genre and same people, after its closest in kind
  let alike = $state<TitleItem[]>([]);
  let loading = $state(true);
  let error = $state('');
  let backdropFailed = $state(false);
  let pickedSeason = $state<number | null>(null);
  let chosenFile = $state<number | null>(null);
  let chosen = $state<Section | null>(null);
  let deferred = $state(false);
  let reader = $state<HTMLDialogElement>();

  async function loadDetail(id: number) {
    loading = true;
    error = '';
    backdropFailed = false;
    pickedSeason = null;
    chosenFile = null;
    chosen = null;
    deferred = false;
    saga = [];
    alike = [];
    try {
      const res = await api.detail(id);
      if (res.item.kind === 'movie') {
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
      data = res;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      data = null;
    } finally {
      loading = false;
    }
    await tick();
    restoreFocus(`detail:${id}`);
    // a title opened lands the remote on its first action, as the tvOS page does
    if (!document.querySelector('.detail-screen')?.contains(document.activeElement)) {
      document.querySelector<HTMLElement>('.detail-screen .actions button')?.focus();
    }
  }

  // Each write is shown at once and taken back if the core refuses it.
  async function write(patch: Partial<DetailResponse['detail']>, send: () => Promise<unknown>) {
    if (!data) return;
    const before = data.detail;
    data.detail = { ...before, ...patch };
    try {
      await send();
    } catch {
      if (data) data.detail = before;
    }
  }

  function setVerdict(v: ApiVerdict) {
    if (!data) return;
    const next = data.detail.verdict === v ? null : v;
    const id = data.item.id;
    void write({ verdict: next }, () => api.setVerdict(id, next));
  }

  async function setAside() {
    if (!data || deferred) return;
    try {
      await api.deferTonight(data.item.id);
      deferred = true;
    } catch {
      // nothing to set aside tonight: the item stays as it was
    }
  }

  $effect(() => {
    void loadDetail(titleId);
  });

  // TMDB is asked on the first open: the trailer is read again each time the host settles work, until it lands
  $effect(() => {
    if (data?.trailer?.state !== 'fetching') return;
    const id = data.item.id;
    let since = data.changes;
    let live = true;
    void (async () => {
      while (live) {
        await api.changes(since);
        const read = await api.trailer(id);
        if (!live || data?.item.id !== id) return;
        if (read.trailer?.state !== 'fetching') return void (data.trailer = read.trailer);
        since = read.changes;
      }
    })().catch(() => {});
    return () => {
      live = false;
    };
  });
  let trailerKey = $derived(data?.trailer?.state === 'ready' ? data.trailer.youtube_key : undefined);

  // The closest in kind first, then the same genre, then the same people, each once and none of the saga.
  let related = $derived.by(() => {
    const seen = new Set(saga.map((i) => i.id));
    return [...(data?.similar ?? []), ...alike].filter((i) => !seen.has(i.id) && seen.add(i.id));
  });

  let seasons = $derived(Array.from(new Set(episodes.map((e) => e.season ?? 0))).sort((a, b) => (a || 1e9) - (b || 1e9)));
  let shownSeason = $derived(pickedSeason ?? data?.up_next?.season ?? seasons[0] ?? 0);
  let seasonEpisodes = $derived(episodes.filter((e) => (e.season ?? 0) === shownSeason));

  let upNext = $derived(data?.up_next ?? null);
  let startFile = $derived(
    data ? (upNext?.file_id ?? chosenFile ?? data.detail.resume_file_id ?? data.item.first_file_id ?? null) : null,
  );
  let resumeAt = $derived(upNext ? upNext.resume_position_secs : (data?.detail.resume_position_secs ?? 0));
  let resumeOf = $derived(upNext ? upNext.resume_duration_secs : (data?.detail.resume_duration_secs ?? 0));
  let resuming = $derived(resumeAt > 0 && (upNext !== null || chosenFile === null || chosenFile === data?.detail.resume_file_id));
  let code = $derived(upNext ? formatEpisodeCode(upNext.season, upNext.episode, lang) : '');
  let playLabel = $derived(
    resuming
      ? code
        ? translate(lang, 'detail.resumeEpisode', { episode: code })
        : translate(lang, 'detail.resume')
      : code
        ? translate(lang, 'detail.playEpisode', { episode: code })
        : translate(lang, 'detail.play'),
  );

  // Genre, year, length and who directed it on one line; a show counts its seasons instead of a length.
  let metaLine = $derived.by(() => {
    if (!data) return '';
    const d = data.detail;
    const realSeasons = seasons.filter((s) => s > 0).length;
    return [
      d.genres.slice(0, 2).join(', '),
      data.item.year,
      data.item.kind === 'movie' && d.runtime_secs > 0 ? formatDuration(d.runtime_secs, lang) : '',
      data.item.kind === 'show' && realSeasons > 1 ? translate(lang, 'detail.seasonCount', { n: realSeasons }) : '',
      d.directors[0]?.name,
    ]
      .filter(Boolean)
      .join('  ·  ');
  });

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

  let sections = $derived.by((): Section[] => {
    if (!data) return [];
    const out: Section[] = data.item.kind === 'show' && episodes.length > 0 ? ['episodes'] : [];
    if (people.length > 0) out.push('cast');
    if (saga.length > 0) out.push('saga');
    if (related.length > 0) out.push('similar');
    out.push('info');
    return out;
  });
  let shown = $derived(chosen && sections.includes(chosen) ? chosen : sections[0]);

  const SECTION_LABEL: Record<Section, string> = {
    episodes: 'detail.sectionEpisodes',
    cast: 'detail.sectionCast',
    saga: 'detail.sectionSaga',
    similar: 'detail.sectionSimilar',
    info: 'detail.sectionInfo',
  };

  // The details section in reading order: the people, the reception, then what the file holds.
  let facts = $derived.by(() => {
    if (!data) return [];
    const d = data.detail;
    const out: { label: string; value: string; source?: string }[] = [];
    const names = (list: { name: string }[]) => list.map((p) => p.name).join(', ');
    const fact = (key: string, value: string, source?: string) => {
      if (value) out.push({ label: translate(lang, key), value, source });
    };
    fact('detail.directedBy', names(d.directors));
    fact('detail.writing', names(d.writers));
    fact('detail.music', names(d.composers));
    fact(
      'detail.tone',
      d.tones
        .map((t) => translate(lang, `tone.${t}`))
        .map((w) => w[0].toUpperCase() + w.slice(1))
        .join(', '),
    );
    for (const [key, score] of [
      ['detail.critics', d.critics],
      ['detail.audience', d.audience],
    ] as const) {
      if (score?.source === 'imdb' || score?.source === 'themoviedb') {
        fact(key, `${score.value.toLocaleString(lang, { minimumFractionDigits: 1, maximumFractionDigits: 1 })}/10`, score.source === 'imdb' ? 'IMDb' : 'TMDB');
      } else if (score?.source === 'rottentomatoes') {
        fact(key, `${Math.round(score.value * 10)}%`, 'Rotten Tomatoes');
      }
    }
    if (d.watched && d.plays > 1) fact('detail.seen', translate(lang, 'detail.seenCount', { count: d.plays }));
    const m = shownMedia;
    if (m) {
      fact('detail.video', mediaBadges(m).filter((b) => b !== 'Atmos' && !/^\d\.\d$/.test(b)).join(', '));
      const layout = m.audio_channels === 1 ? 'Mono' : m.audio_channels === 2 ? 'Stereo' : m.audio_channels > 2 ? `${m.audio_channels - 1}.1` : '';
      fact('detail.sound', [m.atmos ? 'Dolby Atmos' : '', [m.audio_codec.toUpperCase(), layout].filter(Boolean).join(' ')].filter(Boolean).join('  ·  '));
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
      fact('detail.languages', languages(m.audio_languages));
      fact('detail.subtitles', languages(m.subtitle_languages));
    }
    if (d.versions.length > 1) {
      fact('detail.versions', d.versions.map((v) => versionLabel(v)).join('\n'));
    } else {
      fact('detail.size', formatFileSize(d.versions[0]?.size_bytes ?? 0, lang));
    }
    return out;
  });

  function versionLabel(v: DetailResponse['detail']['versions'][number]): string {
    return [v.edition, ...mediaBadges(v.media), formatFileSize(v.size_bytes, lang), v.runtime_secs > 0 ? formatDuration(v.runtime_secs, lang) : '']
      .filter(Boolean)
      .join('  ·  ');
  }

  // Everything not done every time: the start of a title left off, the copy to play, the verdict, tonight.
  let moreItems = $derived.by((): MenuItem[] => {
    if (!data) return [];
    const d = data.detail;
    const id = data.item.id;
    const items: MenuItem[] = [];
    if (resuming && startFile !== null) {
      const file = startFile;
      items.push({ label: translate(lang, 'detail.playFromStart'), run: () => onPlay(id, file, playSurface, true) });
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
      ['loved', 'detail.love'],
      ['up', 'detail.like'],
      ['down', 'detail.dislike'],
    ] as const) {
      items.push({ label: translate(lang, key), checked: d.verdict === v, run: () => setVerdict(v) });
    }
    items.push({
      label: translate(lang, deferred ? 'detail.deferred' : 'tonight.notTonight'),
      checked: deferred,
      run: setAside,
    });
    return items;
  });

  let playSurface = $derived<LaunchSurface>(originSurface ?? { surface: 'detail' });

  // A season opens on the episode up next, at the rail's start.
  let episodeRail = $state<HTMLElement>();
  $effect(() => {
    void shownSeason;
    const card = episodeRail?.querySelector<HTMLElement>('[data-up-next]');
    const first = episodeRail?.firstElementChild as HTMLElement | null | undefined;
    if (episodeRail && first) episodeRail.scrollLeft = card ? card.offsetLeft - first.offsetLeft : 0;
  });

  // The marks of the copy that would play: its definition, its range, its sound.
  let marks = $derived.by(() => {
    const m = shownMedia;
    if (!m) return [];
    const res = m.video_resolution.toLowerCase();
    return [
      res === '' ? '' : res === '4k' || res === '2160' ? '4K' : res === 'sd' ? 'SD' : 'HD',
      m.dynamic_range === 'dolby_vision' ? 'Dolby Vision' : m.dynamic_range ? 'HDR' : '',
      m.atmos ? 'Atmos' : m.audio_channels > 2 ? `${m.audio_channels - 1}.1` : '',
    ].filter(Boolean);
  });
</script>

{#snippet glyph(name: 'play' | 'trailer' | 'plus' | 'check' | 'eye' | 'eye-fill' | 'more')}
  <svg viewBox="0 0 28 28" aria-hidden="true" class={`g-${name}`}>
    {#if name === 'play'}<path d="M8 4.5v19l15-9.5z" />
    {:else if name === 'trailer'}<rect x="3" y="6" width="22" height="16" rx="3" /><path d="M12 10.5v7l6-3.5z" />
    {:else if name === 'plus'}<path d="M14 5v18M5 14h18" />
    {:else if name === 'check'}<path d="M5 14.5l6 6L23 8" />
    {:else if name === 'more'}<circle cx="6" cy="14" r="2.3" /><circle cx="14" cy="14" r="2.3" /><circle cx="22" cy="14" r="2.3" />
    {:else}<path d="M2 14s4.5-8.5 12-8.5S26 14 26 14s-4.5 8.5-12 8.5S2 14 2 14z" /><circle cx="14" cy="14" r="4" />
    {/if}
  </svg>
{/snippet}

<div class="detail-screen">
  <div class="column">
    <h1 class="t-display title" class:wrapped={(data?.item.name.length ?? 0) > 18}>{data?.item.name ?? ''}</h1>
    {#if loading}
      <div class="placeholder" aria-label={translate(lang, 'common.loading')}>
        <span style:width="520px"></span><span style:width="880px"></span><span style:width="640px"></span>
      </div>
    {:else if error || !data}
      <p class="error">{error || translate(lang, 'common.empty')}</p>
      <div class="actions">
        <button type="button" class="play" onclick={() => loadDetail(titleId)}>{translate(lang, 'common.retry')}</button>
      </div>
    {:else}
      {#if metaLine}<p class="meta t-tabular">{metaLine}</p>{/if}
      {#if marks.length > 0}
        <p class="badges">
          {#each marks as badge (badge)}<span>{badge}</span>{/each}
        </p>
      {/if}
      {#if data.detail.overview}
        <!-- three lines and a press for the rest -->
        <button type="button" class="overview" onclick={() => reader?.showModal()}>{data.detail.overview}</button>
        <dialog class="reader" bind:this={reader} aria-label={data.item.name}>
          <h2 class="t-title">{data.item.name}</h2>
          <p>{data.detail.overview}</p>
          <button type="button" class="btn" onclick={() => reader?.close()}>{translate(lang, 'common.close')}</button>
        </dialog>
      {/if}

      <div class="actions" data-focus-section>
        {#if startFile !== null}
          {@const file = startFile}
          <button
            type="button"
            class="play"
            data-focus-key="detail:play"
            aria-label={resuming ? `${playLabel}, ${formatTimecode(resumeAt)}` : playLabel}
            onclick={() => data && onPlay(data.item.id, file, playSurface)}
          >
            {@render glyph('play')}
            <span class="play-label">{playLabel}</span>
            {#if resuming && resumeOf > 0}
              <span class="played"><span style:width={`${Math.min(1, resumeAt / resumeOf) * 100}%`}></span></span>
              <span class="left">{translate(lang, 'detail.remaining', { time: formatDuration(resumeOf - resumeAt, lang) })}</span>
            {/if}
          </button>
        {/if}
        {#if trailerKey}
          {@const key = trailerKey}
          <button
            type="button"
            class="round"
            data-focus-key="detail:trailer"
            aria-label={translate(lang, 'detail.trailer')}
            onclick={() => window.open(`https://www.youtube.com/watch?v=${key}`, '_blank', 'noopener')}
          >
            {@render glyph('trailer')}
            <span class="name">{translate(lang, 'detail.trailer')}</span>
          </button>
        {/if}
        <button
          type="button"
          class="round"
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
          {@render glyph(data.detail.in_watchlist ? 'check' : 'plus')}
          <span class="name">{translate(lang, data.detail.in_watchlist ? 'detail.inList' : 'detail.addToList')}</span>
        </button>
        <button
          type="button"
          class="round"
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
          {@render glyph(data.detail.watched ? 'eye-fill' : 'eye')}
          <span class="name">{translate(lang, data.detail.watched ? 'detail.seen' : 'detail.markWatched')}</span>
        </button>
        <Menu label={translate(lang, 'detail.more')} trigger="round" focusKey="detail:more" items={moreItems}>
          {@render glyph('more')}
          <span class="name">{translate(lang, 'detail.more')}</span>
        </Menu>
      </div>
    {/if}
  </div>

  {#if data && !loading}
    <!-- one section at a time under a row of tabs; the remote on a tab shows its section -->
    <div class="below">
      <div class="tabs" role="tablist" data-focus-section>
        {#each sections as section (section)}
          <button
            type="button"
            role="tab"
            class="tab"
            aria-selected={section === shown}
            onfocus={() => (chosen = section)}
            onclick={() => (chosen = section)}
          >
            {translate(lang, SECTION_LABEL[section])}
          </button>
        {/each}
      </div>

      <div class="section" role="tabpanel">
        {#if shown === 'episodes'}
          {#if seasons.length > 1}
            <div class="seasons" data-focus-section>
              {#each seasons as s (s)}
                <button
                  type="button"
                  class="chip"
                  class:active={s === shownSeason}
                  aria-current={s === shownSeason}
                  onfocus={() => (pickedSeason = s)}
                  onclick={() => (pickedSeason = s)}
                >
                  {s === 0 ? translate(lang, 'detail.specials') : translate(lang, 'detail.season', { number: s })}
                </button>
              {/each}
            </div>
          {/if}
          <div class="rail episodes" data-focus-section bind:this={episodeRail}>
            {#each seasonEpisodes as ep (ep.file_id)}
              {@const veiled = !ep.watched && ep.resume_position_secs <= 0}
              <button
                type="button"
                class="episode"
                data-up-next={ep.file_id === upNext?.file_id ? '' : undefined}
                onclick={() => data && onPlay(data.item.id, ep.file_id, playSurface)}
              >
                <span class="still">
                  <span class="plate">{ep.episode ?? ''}</span>
                  <img src={api.artworkUrl('still', ep.file_id)} alt="" loading="lazy" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.display = 'none')} />
                  {#if ep.resume_position_secs > 0 && ep.resume_duration_secs > 0}
                    <span class="progress"><span style:width={`${Math.min(1, ep.resume_position_secs / ep.resume_duration_secs) * 100}%`}></span></span>
                  {/if}
                </span>
                <span class="words">
                  <span class="kicker">
                    {#if ep.file_id === upNext?.file_id}<b>{translate(lang, 'detail.upNext')}</b>
                    {:else if ep.watched}{translate(lang, 'detail.seen')}{/if}
                    {#if ep.runtime_secs > 0}<span>{formatDuration(ep.runtime_secs, lang)}</span>{/if}
                  </span>
                  <span class="heading">{ep.episode ? `${ep.episode}. ` : ''}{ep.title || ep.name}</span>
                  {#if ep.summary}<span class="summary" class:veiled>{ep.summary}</span>{/if}
                </span>
              </button>
            {/each}
          </div>
        {:else if shown === 'cast'}
          <div class="rail faces" data-focus-section>
            {#each people as person, i (i)}
              <button type="button" class="face" onclick={() => onOpenPerson(person.person_id, person.name)}>
                <span class="disc">
                  <span class="initials">{person.name.split(/\s+/).slice(0, 2).map((w) => w[0]).join('').toUpperCase()}</span>
                  {#if person.person_id}
                    <img src={api.artworkUrl('face', person.person_id)} alt="" loading="lazy" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.display = 'none')} />
                  {/if}
                </span>
                <span class="who">{person.name}</span>
                {#if person.character}<span class="role">{person.character}</span>{/if}
              </button>
            {/each}
          </div>
        {:else if shown === 'saga' || shown === 'similar'}
          <div class="rail" data-focus-section>
            {#each shown === 'saga' ? saga : related as item (item.id)}
              <PosterCard
                {item}
                {lang}
                focusKey={`detail:${shown}:${item.id}`}
                onOpen={() => onOpenTitle(item.id, { surface: 'detail' })}
              />
            {/each}
          </div>
        {:else}
          <dl class="facts">
            {#each facts as f (f.label)}
              <div>
                <dt class="t-label">{f.label}</dt>
                <dd>{f.value}{#if f.source}<span class="source"> {f.source}</span>{/if}</dd>
              </div>
            {/each}
          </dl>
        {/if}
      </div>
    </div>
  {/if}

  <!-- after the page, so the sections focused can step it back -->
  <div class="backdrop" aria-hidden="true">
    {#if data && !backdropFailed}
      <img src={api.artworkUrl('backdrop', data.item.id)} alt="" onerror={() => (backdropFailed = true)} />
    {/if}
  </div>
</div>

<style>
  .detail-screen {
    position: relative;
    min-height: 100vh;
    padding: var(--s104) 0 var(--s64);
  }

  .backdrop {
    position: fixed;
    inset: 0;
    z-index: -1;
    background: var(--bg-0);
  }

  .backdrop img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center 22%;
  }

  /* the hero's ramps: across under the column, and up from the foot */
  .backdrop::after {
    content: '';
    position: absolute;
    inset: 0;
    background:
      linear-gradient(90deg, rgba(11, 11, 15, 0.9) 0%, rgba(11, 11, 15, 0.4) 60%, transparent 100%),
      linear-gradient(to top, var(--bg-0) 0%, rgba(11, 11, 15, 0.6) 45%, transparent 100%);
    transition: background-color var(--dur-backdrop) ease-out;
  }

  /* past the actions the picture steps back behind the sections */
  .below:focus-within ~ .backdrop::after {
    background-color: rgba(11, 11, 15, 0.6);
  }

  .column {
    padding: 0 var(--gutter);
    max-width: 1200px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
  }

  /* the lettering's box is fixed whatever fills it, so the facts under it never move */
  .title {
    margin: 0;
    width: var(--measure);
    height: 180px;
    padding-bottom: 12px;
    display: flex;
    align-items: flex-end;
    white-space: nowrap;
  }

  .title.wrapped {
    font-size: 72px;
    white-space: normal;
  }

  .meta {
    margin: var(--s24) 0 0;
    max-width: var(--measure);
    font-size: var(--type-body);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .badges {
    margin: var(--s16) 0 0;
    display: flex;
    gap: var(--s8);
  }

  .badges span {
    padding: 2px var(--s8);
    border: 1.5px solid var(--text-secondary);
    border-radius: var(--radius-badge);
    font-size: var(--type-label);
    font-weight: 600;
    text-transform: uppercase;
  }

  .overview {
    margin: var(--s16) 0 0 -16px;
    padding: 12px 16px;
    max-width: calc(var(--measure) + 32px);
    border-radius: var(--radius-card);
    font-size: var(--type-body);
    line-height: 40px;
    text-align: left;
    color: var(--text);
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
    outline: none;
    transition: background-color var(--dur-focus) ease-out;
  }

  .overview:focus-visible {
    background: var(--glass-raised);
  }

  .reader {
    width: 100vw;
    max-width: none;
    height: 100vh;
    max-height: none;
    margin: 0;
    padding: var(--s64) calc((100vw - 1200px) / 2);
    border: none;
    background: rgba(11, 11, 15, 0.94);
    color: var(--text);
    font-size: var(--type-body);
    line-height: 40px;
  }

  .reader h2 {
    margin: 0 0 var(--s24);
  }

  .error {
    margin: var(--s24) 0 0;
    font-size: var(--type-caption);
    color: var(--error);
  }

  .placeholder {
    display: flex;
    flex-direction: column;
    gap: var(--s16);
    padding-top: var(--s24);
  }

  .placeholder span {
    height: 24px;
    border-radius: var(--radius-pill);
    background: var(--bg-2);
  }

  /* the name a round button shows under itself is kept below the row, so no name moves it */
  .actions {
    display: flex;
    align-items: center;
    gap: var(--s24);
    padding: var(--s40) 0 calc(var(--s16) + 28px);
  }

  .play {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--s16);
    /* never narrower than three of the round buttons, inside its own inset */
    min-width: calc(3 * 76px + 2 * var(--s40));
    height: 76px;
    padding: 0 var(--s40);
    border-radius: var(--radius-pill);
    background: var(--white);
    color: var(--on-white);
    font-size: var(--type-headline);
    font-weight: 600;
    white-space: nowrap;
    box-shadow: var(--shadow-rest);
    outline: none;
    transition:
      transform var(--dur-focus) ease-out,
      box-shadow var(--dur-focus) ease-out;
  }

  .play:focus-visible,
  .play:hover {
    transform: scale(var(--focus-wide));
    box-shadow: var(--shadow-focus);
  }


  .played {
    width: 96px;
    height: 6px;
    border-radius: 3px;
    background: rgba(11, 11, 15, 0.25);
    overflow: hidden;
  }

  .played span {
    display: block;
    height: 100%;
    background: currentColor;
  }

  .left {
    font-size: var(--type-caption);
    font-weight: 400;
  }

  .actions :global(.round) {
    position: relative;
    flex: none;
    width: 76px;
    height: 76px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--glass-raised);
    color: var(--text);
    outline: none;
    transition:
      transform var(--dur-focus) ease-out,
      background-color var(--dur-focus) ease-out,
      color var(--dur-focus) ease-out;
  }

  .actions :global(.round.on) {
    background: var(--glass-accented);
    color: var(--accent);
  }

  .actions :global(.round:focus-visible),
  .actions :global(.round:hover) {
    background: var(--white);
    color: var(--on-white);
    transform: scale(var(--focus-wide));
  }

  .actions svg {
    width: 28px;
    height: 28px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2.6;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .actions .g-play,
  .actions .g-more,
  .actions .g-eye-fill path {
    fill: currentColor;
    stroke: none;
  }

  .actions .g-eye-fill circle {
    fill: var(--bg-0);
    stroke: none;
  }

  :global(.round:focus-visible) .g-eye-fill circle {
    fill: var(--white);
  }

  .name {
    position: absolute;
    top: calc(76px + var(--s16));
    left: 50%;
    translate: -50% 0;
    font-size: var(--type-caption);
    color: var(--white);
    white-space: nowrap;
    opacity: 0;
    transition: opacity var(--dur-focus) ease-out;
  }

  :global(.round:focus-visible) .name {
    opacity: 1;
  }

  .below {
    padding-top: var(--pill-top);
  }

  /* the tabs' fill taken back, so the first word lines up with the column */
  .tabs {
    display: flex;
    gap: var(--s8);
    padding-left: calc(var(--gutter) - var(--s24));
  }

  .tab {
    padding: var(--s8) var(--s24);
    border-radius: var(--radius-pill);
    font-size: var(--type-body);
    font-weight: 600;
    color: var(--text-muted);
    outline: none;
    transition:
      transform var(--dur-focus) ease-out,
      background-color var(--dur-focus) ease-out,
      color var(--dur-focus) ease-out;
  }

  .tab[aria-selected='true'] {
    color: var(--white);
  }

  .tab:focus-visible,
  .tab:hover {
    background: var(--white);
    color: var(--on-white);
    box-shadow: var(--shadow-focus);
    transform: scale(var(--focus-wide));
  }

  .section {
    padding-top: var(--s24);
  }

  .seasons {
    display: flex;
    gap: var(--s16);
    padding: var(--s8) var(--gutter);
  }

  .rail {
    display: flex;
    gap: var(--s24);
    overflow-x: auto;
    padding: 15px var(--gutter);
    scroll-padding-inline: var(--gutter);
    scrollbar-width: none;
  }

  .episodes {
    position: relative;
    gap: var(--s40);
    padding-block: 12px;
  }

  .episode {
    flex: 0 0 var(--landscape-w);
    display: flex;
    flex-direction: column;
    text-align: left;
    outline: none;
  }

  .still {
    position: relative;
    height: 225px;
    display: grid;
    place-items: center;
    border-radius: var(--radius-card);
    overflow: hidden;
    background: var(--bg-2);
    box-shadow: var(--shadow-rest);
    transition:
      transform var(--dur-focus) ease-out,
      box-shadow var(--dur-focus) ease-out;
  }

  .episode:focus-visible .still,
  .episode:hover .still {
    transform: scale(var(--focus-lift));
    box-shadow: var(--shadow-focus);
  }

  .still img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .plate {
    font-size: 64px;
    font-weight: 800;
    letter-spacing: -1px;
    color: var(--text-muted);
  }

  .progress {
    position: absolute;
    left: 16px;
    right: 16px;
    bottom: 16px;
    height: 6px;
    border-radius: 3px;
    background: rgba(244, 241, 250, 0.3);
    overflow: hidden;
  }

  .progress span {
    display: block;
    height: 100%;
    background: var(--white);
  }

  .words {
    display: flex;
    flex-direction: column;
    gap: var(--s8);
    padding-top: var(--s16);
    transition: translate var(--dur-focus) ease-out;
  }

  .episode:focus-visible .words {
    translate: 0 9px;
  }

  .kicker {
    display: flex;
    gap: var(--s16);
    font-size: var(--type-caption-compact);
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .kicker b {
    color: var(--accent);
  }

  .heading {
    font-size: var(--type-caption);
    font-weight: 600;
    color: var(--text);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .summary {
    font-size: var(--type-caption-compact);
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  /* bars in place of the words of an episode not reached: nothing to read */
  .summary.veiled {
    color: transparent;
    background: repeating-linear-gradient(transparent 0 4px, var(--bg-2) 4px 18px, transparent 18px 22px);
  }

  .faces {
    padding-block: 14px;
  }

  .face {
    flex: 0 0 160px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--s8);
    text-align: center;
    outline: none;
  }

  .disc {
    position: relative;
    width: 160px;
    height: 160px;
    margin-bottom: var(--s8);
    display: grid;
    place-items: center;
    border-radius: 50%;
    overflow: hidden;
    background: var(--bg-2);
    box-shadow: var(--shadow-rest);
    transition:
      transform var(--dur-focus) ease-out,
      box-shadow var(--dur-focus) ease-out;
  }

  .face:focus-visible .disc,
  .face:hover .disc {
    transform: scale(var(--focus-lift));
    box-shadow: var(--shadow-focus);
  }

  .disc img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .initials {
    font-size: 44px;
    font-weight: 700;
    color: var(--text-muted);
  }

  .who,
  .role {
    font-size: var(--type-caption-compact);
    color: var(--text);
  }

  .role {
    color: var(--text-muted);
  }

  .facts {
    margin: 0;
    padding: var(--s16) var(--gutter) 0;
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: var(--s40);
  }

  .facts dd {
    margin: var(--s8) 0 0;
    font-size: var(--type-caption);
    color: var(--text);
    white-space: pre-line;
  }

  .source {
    color: var(--text-muted);
  }
</style>
