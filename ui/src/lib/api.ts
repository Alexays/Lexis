import type {
  AddJellyfinParams,
  ApiMediaKind,
  ApiVerdict,
  AskFilters,
  AskResult,
  BootstrapResponse,
  DetailResponse,
  Duel,
  DuoResponse,
  EpisodeRef,
  EveningState,
  Guest,
  HomeReason,
  HomeResponse,
  HostPrefs,
  Lang,
  LaunchSurface,
  LibraryResponse,
  LibrarySort,
  PersonDetail,
  PlayResponse,
  PlayStatsResponse,
  PlexPollResponse,
  RecoStats,
  SearchResults,
  SourceInfo,
  SourcesResponse,
  StepAsideReach,
  TasteResponse,
  TitleItem,
  TonightResponse,
  TonightTrio,
} from './types.ts';

export class ApiError extends Error {
  status: number;
  code: string;
  sourceId?: string;

  constructor(status: number, code: string, message: string, sourceId?: string) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.sourceId = sourceId;
  }
}

export interface BootAuth {
  token: string;
  apiBase: string;
  cleanUrl: string | null;
}

/**
 * Extracts `?token=` (and optional `?api=` origin for Vite dev) from a URL,
 * returning the stripped URL so `history.replaceState` removes the secret
 * from the visible location bar immediately on boot.
 */
export function extractBootAuth(href: string): BootAuth {
  try {
    const url = new URL(href);
    const token = url.searchParams.get('token') ?? '';
    const apiBase = (url.searchParams.get('api') ?? '').replace(/\/+$/, '');
    let changed = false;
    if (url.searchParams.has('token')) {
      url.searchParams.delete('token');
      changed = true;
    }
    if (url.searchParams.has('api')) {
      url.searchParams.delete('api');
      changed = true;
    }
    const cleanUrl = changed
      ? `${url.pathname}${url.search ? url.search : ''}${url.hash}`
      : null;
    return { token, apiBase, cleanUrl };
  } catch {
    return { token: '', apiBase: '', cleanUrl: null };
  }
}

export type ArtworkKind = 'poster' | 'backdrop' | 'thumb' | 'logo' | 'face' | 'still';

export function buildArtworkUrl(
  kind: ArtworkKind,
  id: number,
  token: string,
  apiBase = '',
): string {
  const base = `${apiBase}/api/artwork/${kind}/${id}`;
  return token ? `${base}?token=${encodeURIComponent(token)}` : base;
}

export function buildSubtitleUrl(url: string, token: string, apiBase = ''): string {
  const base = url.startsWith('http') ? url : `${apiBase}${url}`;
  if (!token) return base;
  const sep = base.includes('?') ? '&' : '?';
  return `${base}${sep}token=${encodeURIComponent(token)}`;
}

export function resolvePlayUrl(
  play: Pick<PlayResponse, 'url' | 'is_stitch_source'>,
  token: string,
  apiBase = '',
): string {
  if (play.is_stitch_source || play.url.startsWith('stitch-source:')) {
    return play.url;
  }
  const sep = play.url.includes('?') ? '&' : '?';
  const base = play.url.startsWith('http') ? play.url : `${apiBase}${play.url}`;
  return token ? `${base}${sep}token=${encodeURIComponent(token)}` : base;
}

export function localTzOffsetSecs(): number {
  return -new Date().getTimezoneOffset() * 60;
}

export interface ApiClientConfig {
  token: string;
  apiBase?: string;
  fetchImpl?: typeof fetch;
}

export function createApiClient(config: ApiClientConfig) {
  let token = config.token;
  const apiBase = (config.apiBase ?? '').replace(/\/+$/, '');
  const fetchFn = config.fetchImpl ?? globalThis.fetch.bind(globalThis);

  function headers(hasBody: boolean): Record<string, string> {
    const h: Record<string, string> = {};
    if (token) h['Authorization'] = `Bearer ${token}`;
    if (hasBody) h['Content-Type'] = 'application/json';
    return h;
  }

  async function request<T>(
    method: 'GET' | 'POST' | 'DELETE',
    path: string,
    body?: unknown,
  ): Promise<T> {
    const hasBody = body !== undefined;
    const res = await fetchFn(`${apiBase}${path}`, {
      method,
      headers: headers(hasBody),
      body: hasBody ? JSON.stringify(body) : undefined,
    });

    const text = await res.text();
    let parsed: unknown = null;
    if (text) {
      try {
        parsed = JSON.parse(text);
      } catch {
        parsed = null;
      }
    }

    if (!res.ok) {
      const errObj = (parsed ?? {}) as { error?: string; message?: string; source_id?: string };
      throw new ApiError(
        res.status,
        errObj.error ?? 'http_error',
        errObj.message ?? `HTTP ${res.status}`,
        errObj.source_id,
      );
    }

    return parsed as T;
  }

  return {
    getToken: () => token,
    setToken: (next: string) => {
      token = next;
    },
    artworkUrl: (kind: ArtworkKind, id: number) => buildArtworkUrl(kind, id, token, apiBase),
    subtitleUrl: (url: string) => buildSubtitleUrl(url, token, apiBase),
    mediaUrl: (play: Pick<PlayResponse, 'url' | 'is_stitch_source'>) =>
      resolvePlayUrl(play, token, apiBase),

    bootstrap: () => request<BootstrapResponse>('GET', '/api/bootstrap'),

    getPrefs: () =>
      request<{ prefs: HostPrefs; step_aside_reach: StepAsideReach; tonight_passes: number }>(
        'GET',
        '/api/prefs',
      ),
    patchPrefs: (
      patch: Partial<HostPrefs> & {
        language?: Lang;
        step_aside_reach?: StepAsideReach;
        tonight_passes?: number;
      },
    ) =>
      request<{ prefs: HostPrefs; step_aside_reach: StepAsideReach; tonight_passes: number }>(
        'POST',
        '/api/prefs',
        patch,
      ),

    home: (kind?: ApiMediaKind) => {
      const qs = new URLSearchParams({ tz: String(localTzOffsetSecs()) });
      if (kind) qs.set('kind', kind);
      return request<HomeResponse>('GET', `/api/home?${qs.toString()}`);
    },
    recordHomeOpen: () => request<{ ok: boolean }>('POST', '/api/home/open', {}),
    rowItems: (reason: HomeReason) =>
      request<{ items: TitleItem[] }>('POST', '/api/row-items', {
        reason,
        tz_offset_secs: localTzOffsetSecs(),
      }),

    tonight: () => request<TonightResponse>('GET', `/api/tonight?tz=${localTzOffsetSecs()}`),
    setEvening: (params: {
      together: boolean;
      window_minutes?: number | null;
      mood?: string | null;
      guest_id?: number | null;
    }) =>
      request<{ trio: TonightTrio | null; evening: EveningState | null }>(
        'POST',
        '/api/tonight/evening',
        { ...params, tz_offset_secs: localTzOffsetSecs() },
      ),
    deferTonight: (titleId: number) =>
      request<{ trio: TonightTrio | null }>('POST', '/api/tonight/defer', {
        title_id: titleId,
        tz_offset_secs: localTzOffsetSecs(),
      }),
    queueTonight: (titleId: number) =>
      request<{ ok: boolean }>('POST', '/api/tonight/queue', { title_id: titleId }),
    tonightDuel: (exclude: number[] = []) =>
      request<{ duel: Duel | null }>('POST', '/api/tonight/duel', {
        exclude,
        tz_offset_secs: localTzOffsetSecs(),
      }),
    tonightChoose: (winner: number, loser: number) =>
      request<{ ok: boolean }>('POST', '/api/tonight/choose', {
        winner,
        loser,
        tz_offset_secs: localTzOffsetSecs(),
      }),

    duo: (guestId?: number | null) => {
      const qs = new URLSearchParams({ tz: String(localTzOffsetSecs()) });
      if (guestId != null) qs.set('guest_id', String(guestId));
      return request<DuoResponse>('GET', `/api/duo?${qs.toString()}`);
    },
    duoAddGuest: (name: string) =>
      request<Guest>('POST', '/api/duo', { action: 'add_guest', name }),
    duoRemoveGuest: (id: number) =>
      request<{ ok: boolean }>('POST', '/api/duo', { action: 'remove_guest', id }),
    duoVote: (titleId: number, liked: boolean, guestId?: number | null) =>
      request<{ ok: boolean }>('POST', '/api/duo', {
        action: 'vote',
        guest_id: guestId ?? null,
        title_id: titleId,
        liked,
      }),
    duoRank: (liked: number[], disliked: number[], guestId?: number | null) =>
      request<{ items: TitleItem[] }>('POST', '/api/duo', {
        action: 'rank',
        guest_id: guestId ?? null,
        liked,
        disliked,
        tz_offset_secs: localTzOffsetSecs(),
      }),

    library: (params: {
      kind: ApiMediaKind;
      sort: LibrarySort;
      genre?: string | null;
      unwatched?: boolean;
      uhd?: boolean;
      offset?: number;
      limit?: number;
    }) => {
      const qs = new URLSearchParams({
        kind: params.kind,
        sort: params.sort,
        offset: String(params.offset ?? 0),
        limit: String(params.limit ?? 60),
      });
      if (params.genre) qs.set('genre', params.genre);
      if (params.unwatched) qs.set('unwatched', 'true');
      if (params.uhd) qs.set('uhd', 'true');
      return request<LibraryResponse>('GET', `/api/library?${qs.toString()}`);
    },

    detail: (titleId: number) => request<DetailResponse>('GET', `/api/detail/${titleId}`),
    detailMore: (titleId: number, rail: 'similar' | 'genre' | 'cast' | 'saga') =>
      request<{ items: TitleItem[] }>('GET', `/api/detail/${titleId}/more?rail=${rail}`),
    episodes: (titleId: number) =>
      request<{ episodes: EpisodeRef[]; up_next: EpisodeRef | null }>(
        'GET',
        `/api/episodes/${titleId}`,
      ),
    person: (personId: number | undefined, personName: string) =>
      personId !== undefined
        ? request<PersonDetail>('GET', `/api/person/${personId}`)
        : request<PersonDetail>('GET', `/api/person?name=${encodeURIComponent(personName)}`),

    search: (q: string, limit = 50) =>
      request<SearchResults>('GET', `/api/search?q=${encodeURIComponent(q)}&limit=${limit}`),
    ask: (query: string) =>
      request<AskResult>('POST', '/api/ask', {
        query,
        tz_offset_secs: localTzOffsetSecs(),
      }),
    askWith: (filters: AskFilters) =>
      request<AskResult>('POST', '/api/ask', {
        filters,
        tz_offset_secs: localTzOffsetSecs(),
      }),

    reportWatch: (
      fileId: number,
      positionSecs: number,
      durationSecs: number,
      state: 'playing' | 'paused' | 'stopped',
    ) =>
      request<{ ok: boolean }>('POST', '/api/watch', {
        action: 'report',
        file_id: fileId,
        position_secs: positionSecs,
        duration_secs: durationSecs,
        state,
      }),
    markWatched: (titleId: number, watched: boolean) =>
      request<{ ok: boolean }>('POST', '/api/watch', {
        action: 'mark_watched',
        title_id: titleId,
        watched,
      }),
    dismissResume: (titleId: number, dismissed = true) =>
      request<{ ok: boolean }>('POST', '/api/watch', {
        action: 'dismiss_resume',
        title_id: titleId,
        dismissed,
      }),
    setWatchlist: (titleId: number, on: boolean) =>
      request<{ ok: boolean }>('POST', '/api/watch', {
        action: 'watchlist',
        title_id: titleId,
        on,
      }),

    setVerdict: (titleId: number, verdict: ApiVerdict | null) =>
      request<{ ok: boolean }>('POST', '/api/verdict', {
        title_id: titleId,
        verdict,
      }),

    taste: () => request<TasteResponse>('GET', '/api/taste'),
    muteTaste: (leaderTitleId: number, muted: boolean) =>
      request<{ ok: boolean }>('POST', '/api/taste/mute', {
        leader_title_id: leaderTitleId,
        muted,
      }),
    dismissReview: () => request<{ ok: boolean }>('POST', '/api/taste/dismiss-review', {}),

    stats: (days = 30) =>
      request<RecoStats>('GET', `/api/stats?days=${days}&tz=${localTzOffsetSecs()}`),
    recordLaunch: (titleId: number, surface: LaunchSurface) =>
      request<{ ok: boolean }>('POST', '/api/stats/launch', { title_id: titleId, surface }),
    recordInterest: (
      titleId: number,
      kind: 'detail_dwell' | 'trailer' | 'watchlist' | 'chosen',
    ) => request<{ ok: boolean }>('POST', '/api/stats/interest', { title_id: titleId, kind }),

    sources: () => request<SourcesResponse>('GET', '/api/sources'),
    addLocalSource: (root: string, scan = true) =>
      request<{ id: string; sources: SourceInfo[] }>('POST', '/api/sources/local', { root, scan }),
    addJellyfinSource: (params: AddJellyfinParams) =>
      request<{ id: string; sources: SourceInfo[] }>('POST', '/api/sources/jellyfin', {
        server_url: params.serverUrl,
        username: params.username,
        password: params.password,
        api_key: params.apiKey || undefined,
        scan: true,
      }),
    removeSource: (id: string) =>
      request<{ removed: boolean; sources: SourceInfo[] }>(
        'DELETE',
        `/api/sources/${encodeURIComponent(id)}`,
      ),
    scanSources: (full = false, sync = false) =>
      request<{ started: boolean }>('POST', '/api/sources/scan', { full, sync }),

    plexPin: () => request<{ code: string; handle: string }>('POST', '/api/sources/plex/pin', {}),
    plexPoll: (handle: string) =>
      request<PlexPollResponse>('POST', '/api/sources/plex/poll', { handle }),
    plexChoose: (handle: string, choiceId: string, name: string) =>
      request<{ id: string; sources: SourceInfo[] }>('POST', '/api/sources/plex/choose', {
        handle,
        choice_id: choiceId,
        name,
      }),
    plexCancel: (handle: string) =>
      request<{ ok: boolean }>('POST', '/api/sources/plex/cancel', { handle }),

    setTmdbKey: (key: string) =>
      request<{ has_tmdb_key: boolean }>('POST', '/api/tmdb-key', { key }),
    downloadEmbeddings: (model?: string) =>
      request<{ encoder: string }>('POST', '/api/embeddings/download', model ? { model } : {}),

    play: (params: { titleId?: number; fileId?: number; mediaPartIndex?: number }) =>
      request<PlayResponse>('POST', '/api/play', {
        item_id: params.titleId,
        file_id: params.fileId,
        media_part_index: params.mediaPartIndex,
      }),
    playStats: (sessionId: string) =>
      request<PlayStatsResponse>('GET', `/api/play/${encodeURIComponent(sessionId)}/stats`),
    stop: (params: {
      sessionId?: string;
      fileId?: number;
      positionSecs?: number;
      durationSecs?: number;
    }) =>
      request<{ stopped: boolean }>('POST', '/api/stop', {
        session_id: params.sessionId,
        file_id: params.fileId,
        position_secs: params.positionSecs,
        duration_secs: params.durationSecs,
      }),
  };
}

const boot =
  typeof window !== 'undefined'
    ? extractBootAuth(window.location.href)
    : { token: '', apiBase: '', cleanUrl: null };

if (typeof window !== 'undefined' && boot.cleanUrl) {
  window.history.replaceState(null, '', boot.cleanUrl);
}

export const api = createApiClient({
  token: boot.token,
  apiBase: boot.apiBase,
});
