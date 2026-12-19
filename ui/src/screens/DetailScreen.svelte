<script lang="ts">
  import { api } from '../lib/api.ts';
  import {
    formatDuration,
    formatEpisodeCode,
    formatEvidence,
    formatFileSize,
    formatTimecode,
    mediaBadges,
  } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    ApiVerdict,
    DetailResponse,
    EpisodeRef,
    Lang,
    LaunchSurface,
  } from '../lib/types.ts';
  import Badges from '../components/Badges.svelte';
  import PosterRow from '../components/PosterRow.svelte';

  interface Props {
    lang: Lang;
    titleId: number;
    originSurface?: LaunchSurface;
    onPlay: (titleId: number, fileId?: number, surface?: LaunchSurface) => void;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    onOpenPerson: (personId: number | undefined, personName: string) => void;
  }

  let { lang, titleId, originSurface, onPlay, onOpenTitle, onOpenPerson }: Props = $props();

  let data = $state<DetailResponse | null>(null);
  let episodes = $state<EpisodeRef[]>([]);
  let loading = $state(true);
  let error = $state('');
  let backdropFailed = $state(false);
  let selectedSeason = $state<number | null>(null);

  async function loadDetail(id: number) {
    loading = true;
    error = '';
    backdropFailed = false;
    try {
      const res = await api.detail(id);
      data = res;
      if (res.item.kind === 'show') {
        episodes = res.episodes;
        if (episodes.length === 0) {
          const epRes = await api.episodes(id).catch(() => null);
          if (epRes) episodes = epRes.episodes;
        }
        const seasons = Array.from(
          new Set(episodes.map((e) => e.season ?? 0)),
        ).sort((a, b) => a - b);
        const upNextSeason = res.up_next?.season;
        selectedSeason =
          upNextSeason !== undefined && upNextSeason !== null
            ? upNextSeason
            : (seasons.find((s) => s > 0) ?? seasons[0] ?? null);
      } else {
        episodes = [];
        selectedSeason = null;
      }
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      data = null;
    } finally {
      loading = false;
    }
  }

  async function setVerdict(v: ApiVerdict | null) {
    if (!data) return;
    const next = data.detail.verdict === v ? null : v;
    try {
      await api.setVerdict(data.item.id, next);
      data = { ...data, detail: { ...data.detail, verdict: next } };
    } catch {
      // Ignore
    }
  }

  async function toggleWatchlist() {
    if (!data) return;
    const next = !data.detail.in_watchlist;
    try {
      await api.setWatchlist(data.item.id, next);
      data = { ...data, detail: { ...data.detail, in_watchlist: next } };
    } catch {
      // Ignore
    }
  }

  async function toggleWatched() {
    if (!data) return;
    const next = !data.detail.watched;
    try {
      await api.markWatched(data.item.id, next);
      data = { ...data, detail: { ...data.detail, watched: next } };
    } catch {
      // Ignore
    }
  }

  $effect(() => {
    void loadDetail(titleId);
  });

  let seasons = $derived.by(() =>
    Array.from(new Set(episodes.map((e) => e.season ?? 0))).sort((a, b) => a - b),
  );

  let visibleEpisodes = $derived(
    selectedSeason === null
      ? episodes
      : episodes.filter((e) => (e.season ?? 0) === selectedSeason),
  );

  let badges = $derived(mediaBadges(data?.detail.media ?? null));
  let evidenceLine = $derived(formatEvidence(data?.evidence ?? null, lang));
  let runtimeLabel = $derived(data ? formatDuration(data.detail.runtime_secs, lang) : '');

  let primaryPlayLabel = $derived.by(() => {
    if (!data) return translate(lang, 'detail.play');
    if (data.item.kind === 'show' && data.up_next) {
      const code = formatEpisodeCode(data.up_next.season, data.up_next.episode, lang);
      if (data.up_next.resume_position_secs > 0) {
        return translate(lang, 'detail.resumeEpisode', {
          episode: code,
          time: formatTimecode(data.up_next.resume_position_secs),
        });
      }
      return code ? translate(lang, 'detail.playEpisode', { episode: code }) : translate(lang, 'detail.play');
    }
    if (data.detail.resume_file_id && data.detail.resume_position_secs > 0) {
      return translate(lang, 'detail.resume', {
        time: formatTimecode(data.detail.resume_position_secs),
      });
    }
    return translate(lang, 'detail.play');
  });

  let castAndCrew = $derived.by(() => {
    if (!data) return [];
    const list: { person_id: number; name: string; role: string }[] = [];
    for (const d of data.detail.directors) {
      list.push({ person_id: d.person_id, name: d.name, role: translate(lang, 'detail.roleDirector') });
    }
    for (const c of data.detail.cast.slice(0, 14)) {
      list.push({ person_id: c.person_id, name: c.name, role: c.character });
    }
    for (const w of data.detail.writers.slice(0, 3)) {
      list.push({ person_id: w.person_id, name: w.name, role: translate(lang, 'detail.roleWriter') });
    }
    for (const m of data.detail.composers.slice(0, 2)) {
      list.push({ person_id: m.person_id, name: m.name, role: translate(lang, 'detail.roleComposer') });
    }
    return list;
  });

  let playSurface = $derived<LaunchSurface>(originSurface ?? { surface: 'detail' });
</script>

<div class="detail-screen">
  {#if loading}
    <div class="center-state">
      <p class="t-label">{translate(lang, 'common.loading')}</p>
    </div>
  {:else if error || !data}
    <div class="center-state">
      <h1 class="t-title">{error || translate(lang, 'common.empty')}</h1>
      <button type="button" class="btn" onclick={() => loadDetail(titleId)}>
        {translate(lang, 'common.retry')}
      </button>
    </div>
  {:else}
    <!-- Backdrop hero -->
    <section class="hero">
      <div class="backdrop" aria-hidden="true">
        {#if !backdropFailed}
          <img
            src={api.artworkUrl('backdrop', data.item.id)}
            alt=""
            onerror={() => (backdropFailed = true)}
          />
        {/if}
        <div class="scrim"></div>
      </div>

      <div class="hero-inner">
        <div class="meta-line">
          {#if data.item.year}<span class="t-tabular">{data.item.year}</span>{/if}
          {#if runtimeLabel}<span class="t-tabular">{runtimeLabel}</span>{/if}
          {#if data.detail.genres.length > 0}
            <span>{data.detail.genres.slice(0, 3).join(' · ')}</span>
          {/if}
          {#if data.detail.critics}
            <span class="t-tabular">
              {translate(lang, 'detail.critics')} {data.detail.critics.value.toFixed(1)}/10
            </span>
          {/if}
          {#if data.detail.audience}
            <span class="t-tabular">
              {translate(lang, 'detail.audience')} {data.detail.audience.value.toFixed(1)}/10
            </span>
          {/if}
          <Badges items={badges} />
        </div>

        <h1 class="t-display">{data.item.name}</h1>

        {#if evidenceLine}
          <p class="evidence">{evidenceLine}</p>
        {/if}

        {#if data.detail.overview}
          <p class="overview">{data.detail.overview}</p>
        {/if}

        <div class="actions">
          <button
            type="button"
            class="btn btn-primary"
            onclick={() => {
              if (!data) return;
              const targetFile =
                data.up_next?.file_id ?? data.detail.resume_file_id ?? data.item.first_file_id ?? undefined;
              onPlay(data.item.id, targetFile, playSurface);
            }}
          >
            ▶ {primaryPlayLabel}
          </button>

          <button type="button" class="btn" class:btn-accent={data.detail.in_watchlist} onclick={toggleWatchlist}>
            {data.detail.in_watchlist
              ? `✓ ${translate(lang, 'detail.inList')}`
              : `+ ${translate(lang, 'detail.addToList')}`}
          </button>

          <button type="button" class="btn" onclick={toggleWatched}>
            {data.detail.watched
              ? translate(lang, 'detail.markUnwatched')
              : translate(lang, 'detail.markWatched')}
          </button>
        </div>

        <!-- Verdict bar (Loved / Liked / Neutral / Not for Me) -->
        <div class="verdict-bar">
          <span class="t-label">{translate(lang, 'detail.verdict')}</span>
          <div class="verdict-pills">
            <button
              type="button"
              class="chip"
              class:active={data.detail.verdict === 'loved'}
              onclick={() => setVerdict('loved')}
            >
              ♥ {translate(lang, 'detail.loved')}
            </button>
            <button
              type="button"
              class="chip"
              class:active={data.detail.verdict === 'up'}
              onclick={() => setVerdict('up')}
            >
              ↑ {translate(lang, 'detail.liked')}
            </button>
            <button
              type="button"
              class="chip"
              class:active={data.detail.verdict === null}
              onclick={() => setVerdict(null)}
            >
              · {translate(lang, 'detail.meh')}
            </button>
            <button
              type="button"
              class="chip"
              class:active={data.detail.verdict === 'down'}
              onclick={() => setVerdict('down')}
            >
              ↓ {translate(lang, 'detail.nope')}
            </button>
          </div>
        </div>
      </div>
    </section>

    <div class="sections">
      <!-- Multiple file versions for a movie -->
      {#if data.detail.versions.length > 1}
        <section class="section">
          <h2 class="t-row-title">{translate(lang, 'detail.versions')}</h2>
          <div class="versions-row">
            {#each data.detail.versions as v (v.file_id)}
              <button
                type="button"
                class="version-card glass-panel"
                onclick={() => data && onPlay(data.item.id, v.file_id, playSurface)}
              >
                <strong>{v.edition || v.media.video_resolution.toUpperCase() || 'Copy'}</strong>
                <Badges items={mediaBadges(v.media)} />
                <span class="version-meta t-tabular">
                  {formatDuration(v.runtime_secs, lang)} · {formatFileSize(v.size_bytes)}
                </span>
              </button>
            {/each}
          </div>
        </section>
      {/if}

      <!-- Seasons & Episodes -->
      {#if episodes.length > 0}
        <section class="section">
          <div class="section-head">
            <h2 class="t-row-title">{translate(lang, 'detail.sectionEpisodes')}</h2>
            <div class="season-tabs">
              {#each seasons as s (s)}
                <button
                  type="button"
                  class="chip"
                  class:active={selectedSeason === s}
                  onclick={() => (selectedSeason = s)}
                >
                  {s === 0
                    ? translate(lang, 'detail.specials')
                    : translate(lang, 'detail.season', { number: s })}
                </button>
              {/each}
            </div>
          </div>

          <div class="episodes-list">
            {#each visibleEpisodes as ep (ep.file_id)}
              {@const pct =
                ep.resume_duration_secs > 0 ? ep.resume_position_secs / ep.resume_duration_secs : 0}
              <button
                type="button"
                class="episode-row glass-panel"
                onclick={() => data && onPlay(data.item.id, ep.file_id, playSurface)}
              >
                <div class="ep-still">
                  <img
                    src={api.artworkUrl('still', ep.file_id)}
                    alt={ep.title || ep.name}
                    loading="lazy"
                    onerror={(e) => {
                      (e.currentTarget as HTMLImageElement).style.display = 'none';
                    }}
                  />
                  <span class="ep-code t-tabular">
                    {formatEpisodeCode(ep.season, ep.episode, lang) || '▶'}
                  </span>
                  {#if pct > 0}
                    <div class="ep-progress">
                      <div class="ep-progress-fill" style:width={`${Math.min(100, pct * 100)}%`}></div>
                    </div>
                  {/if}
                </div>

                <div class="ep-info">
                  <div class="ep-top">
                    <strong>{ep.title || ep.name}</strong>
                    <span class="ep-dur t-tabular">
                      {#if ep.watched}✓ · {/if}
                      {formatDuration(ep.runtime_secs, lang)}
                    </span>
                  </div>
                  {#if ep.summary}
                    <p class="ep-summary">{ep.summary}</p>
                  {/if}
                </div>
              </button>
            {/each}
          </div>
        </section>
      {/if}

      <!-- Cast & Crew -->
      {#if castAndCrew.length > 0}
        <section class="section">
          <h2 class="t-row-title">{translate(lang, 'detail.sectionCast')}</h2>
          <div class="cast-rail">
            {#each castAndCrew as person (`${person.person_id}-${person.role}`)}
              <button
                type="button"
                class="person-tile"
                onclick={() => onOpenPerson(person.person_id, person.name)}
              >
                <div class="face-circle">
                  <img
                    src={api.artworkUrl('face', person.person_id)}
                    alt={person.name}
                    loading="lazy"
                    onerror={(e) => {
                      (e.currentTarget as HTMLImageElement).style.display = 'none';
                    }}
                  />
                  <span class="face-initials" aria-hidden="true">
                    {person.name
                      .split(/\s+/)
                      .slice(0, 2)
                      .map((w) => w[0])
                      .join('')
                      .toUpperCase()}
                  </span>
                </div>
                <span class="person-name">{person.name}</span>
                {#if person.role}
                  <span class="person-role">{person.role}</span>
                {/if}
              </button>
            {/each}
          </div>
        </section>
      {/if}

      <!-- Similar titles -->
      {#if data.similar.length > 0}
        <PosterRow
          title={translate(lang, 'detail.sectionSimilar')}
          items={data.similar}
          {lang}
          onOpen={(item) => onOpenTitle(item.id, { surface: 'detail' })}
        />
      {/if}
    </div>
  {/if}
</div>

<style>
  .detail-screen {
    min-height: 100vh;
    padding-bottom: var(--s64);
  }

  .center-state {
    min-height: 75vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--s16);
  }

  .hero {
    position: relative;
    min-height: clamp(440px, 60vh, 580px);
    display: flex;
    align-items: flex-end;
    padding: calc(var(--nav-height) + var(--s40)) var(--gutter) var(--s40);
    overflow: hidden;
  }

  .backdrop {
    position: absolute;
    inset: 0;
    background:
      radial-gradient(ellipse 60% 70% at 75% 20%, rgba(182, 156, 255, 0.16), transparent 65%),
      var(--bg-0);
  }

  .backdrop img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center 22%;
    opacity: 0.48;
  }

  .scrim {
    position: absolute;
    inset: 0;
    background:
      linear-gradient(90deg, rgba(11, 11, 15, 0.96) 0%, rgba(11, 11, 15, 0.64) 55%, rgba(11, 11, 15, 0.2) 100%),
      linear-gradient(to top, var(--bg-0) 0%, rgba(11, 11, 15, 0.55) 45%, rgba(11, 11, 15, 0.12) 100%);
  }

  .hero-inner {
    position: relative;
    z-index: 1;
    max-width: 780px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .hero-inner h1 {
    margin: 0;
  }

  .meta-line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    font-size: 13.5px;
    color: var(--text-secondary);
  }

  .evidence {
    margin: 0;
    font-size: 14px;
    font-weight: 500;
    color: var(--accent);
  }

  .overview {
    margin: 0;
    max-width: 680px;
    font-size: 15.5px;
    line-height: 1.55;
    color: var(--text-secondary);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    padding-top: 6px;
  }

  .verdict-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    padding-top: 8px;
  }

  .verdict-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .sections {
    display: flex;
    flex-direction: column;
    gap: var(--s40);
    padding-top: var(--s16);
  }

  .section {
    padding: 0 var(--gutter);
    display: flex;
    flex-direction: column;
    gap: var(--s16);
  }

  .section h2 {
    margin: 0;
  }

  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
  }

  .season-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .versions-row {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
  }

  .version-card {
    padding: 14px 18px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    text-align: left;
    transition: transform var(--dur-focus) var(--ease-calm), border-color var(--dur-focus) var(--ease-calm);
  }

  .version-card:hover,
  .version-card:focus-visible {
    outline: none;
    border-color: var(--white);
    transform: scale(1.02);
  }

  .version-meta {
    font-size: 12.5px;
    color: var(--text-muted);
  }

  .episodes-list {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .episode-row {
    display: grid;
    grid-template-columns: 200px 1fr;
    gap: 18px;
    padding: 12px;
    text-align: left;
    align-items: center;
    transition:
      transform var(--dur-focus) var(--ease-calm),
      background-color var(--dur-focus) var(--ease-calm),
      border-color var(--dur-focus) var(--ease-calm);
  }

  .episode-row:hover,
  .episode-row:focus-visible {
    outline: none;
    background: var(--glass-control);
    border-color: var(--white);
    transform: scale(1.008);
  }

  .ep-still {
    position: relative;
    aspect-ratio: 16 / 9;
    border-radius: var(--radius-poster);
    overflow: hidden;
    background: linear-gradient(155deg, #1b1a26, var(--bg-2));
  }

  .ep-still img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .ep-code {
    position: absolute;
    top: 8px;
    left: 8px;
    padding: 2px 7px;
    border-radius: var(--radius-badge);
    background: rgba(11, 11, 15, 0.78);
    font-size: 11px;
    font-weight: 700;
    color: var(--white);
  }

  .ep-progress {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 4px;
    background: rgba(244, 241, 250, 0.22);
  }

  .ep-progress-fill {
    height: 100%;
    background: var(--white);
  }

  .ep-info {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .ep-top {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
  }

  .ep-dur {
    font-size: 12.5px;
    color: var(--text-muted);
    white-space: nowrap;
  }

  .ep-summary {
    margin: 0;
    font-size: 13.5px;
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .cast-rail {
    display: flex;
    gap: var(--s16);
    overflow-x: auto;
    padding: 8px 4px;
    scrollbar-width: none;
  }

  .cast-rail::-webkit-scrollbar {
    display: none;
  }

  .person-tile {
    flex: 0 0 112px;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 6px;
    outline: none;
  }

  .face-circle {
    position: relative;
    width: 96px;
    height: 96px;
    border-radius: 50%;
    overflow: hidden;
    background: linear-gradient(155deg, #211f30, var(--bg-2));
    border: 2px solid var(--glass-rule);
    display: grid;
    place-items: center;
    transition:
      transform var(--dur-focus) var(--ease-calm),
      border-color var(--dur-focus) var(--ease-calm);
  }

  .person-tile:hover .face-circle,
  .person-tile:focus-visible .face-circle {
    transform: scale(1.06);
    border-color: var(--white);
  }

  .face-circle img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    z-index: 1;
  }

  .face-initials {
    font-size: 24px;
    font-weight: 700;
    color: var(--text-muted);
  }

  .person-name {
    font-size: 13px;
    font-weight: 600;
    color: var(--text);
    line-height: 1.25;
  }

  .person-role {
    font-size: 11.5px;
    color: var(--text-muted);
    line-height: 1.25;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  @media (max-width: 680px) {
    .episode-row {
      grid-template-columns: 130px 1fr;
    }
  }
</style>
