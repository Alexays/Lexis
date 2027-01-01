import type {
  AddJellyfinParams,
  ApiMediaKind,
  ApiVerdict,
  AskFilters,
  AskResult,
  BootstrapResponse,
  DetailResponse,
  EpisodeRef,
  HomeReason,
  HomeResponse,
  HostPrefs,
  LangChoice,
  LaunchSurface,
  Find,
  LibraryResponse,
  LiveFound,
  LiveList,
  LivePlaylist,
  PersonDetail,
  PlayResponse,
  PlayStatsResponse,
  PlexLink,
  PlexPollResponse,
  Programme,
  QueueItem,
  RecoStats,
  SearchResults,
  SkipMark,
  SourceInfo,
  SourcesResponse,
  StepAsideReach,
  TitleItem,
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

export type ArtworkKind = 'poster' | 'backdrop' | 'logo' | 'face' | 'still' | 'channel' | 'programme';

export function buildArtworkUrl(
  kind: ArtworkKind,
  id: number | string,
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

  function headers(body: unknown): Record<string, string> {
    const h: Record<string, string> = {};
    if (token) h['Authorization'] = `Bearer ${token}`;
    // a picture says its own type
    if (body !== undefined && !(body instanceof Blob)) h['Content-Type'] = 'application/json';
    return h;
  }

  async function request<T>(
    method: 'GET' | 'POST' | 'DELETE',
    path: string,
    body?: unknown,
  ): Promise<T> {
    const res = await fetchFn(`${apiBase}${path}`, {
      method,
      headers: headers(body),
      body: body === undefined || body instanceof Blob ? body : JSON.stringify(body),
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

  // A held request occupies a host worker even after its screen closes.
  const waits = new Map<number, Promise<{ changes: number }>>();
  function changes(since: number) {
    const pending = waits.get(since);
    if (pending) return pending;
    const wait = request<{ changes: number }>('GET', `/api/changes?since=${since}`)
      .finally(() => waits.delete(since));
    waits.set(since, wait);
    return wait;
  }

  return {
    artworkUrl: (kind: ArtworkKind, id: number | string) => buildArtworkUrl(kind, id, token, apiBase),
    subtitleUrl: (url: string) => buildSubtitleUrl(url, token, apiBase),
    mediaUrl: (play: Pick<PlayResponse, 'url' | 'is_stitch_source'>) =>
      resolvePlayUrl(play, token, apiBase),

    bootstrap: () => request<BootstrapResponse>('GET', '/api/bootstrap'),

    patchPrefs: (
      patch: Partial<HostPrefs> & {
        language?: LangChoice;
        step_aside_reach?: StepAsideReach;
        tonight_passes?: number;
      },
    ) =>
      request<{ prefs: HostPrefs; step_aside_reach: StepAsideReach; tonight_passes: number }>(
        'POST',
        '/api/prefs',
        patch,
      ),

    /** A language chosen for a title: a series keeps it for itself, a film makes it the general one. */
    setLanguage: (titleId: number, choice: { audio?: string; subtitle?: string }) =>
      request<{ ok: boolean }>('POST', '/api/language', { title_id: titleId, ...choice }),

    home: (kind?: ApiMediaKind) => {
      const qs = new URLSearchParams({ tz: String(localTzOffsetSecs()) });
      if (kind) qs.set('kind', kind);
      return request<HomeResponse>('GET', `/api/home?${qs.toString()}`);
    },
    queue: () => request<{ queue: QueueItem[] }>('GET', '/api/queue'),
    recordHomeOpen: () => request<{ ok: boolean }>('POST', '/api/home/open', {}),
    rowItems: (reason: HomeReason) =>
      request<{ items: TitleItem[] }>('POST', '/api/row-items', {
        reason,
        tz_offset_secs: localTzOffsetSecs(),
      }),

    /** When the evening under way usually ends, in unix seconds; null in the daytime. */
    evening: () => request<{ ends_at: number | null }>('GET', `/api/evening?tz=${localTzOffsetSecs()}`),

    deferTonight: (titleId: number) =>
      request<{ trio: TonightTrio | null }>('POST', '/api/tonight/defer', {
        title_id: titleId,
        tz_offset_secs: localTzOffsetSecs(),
      }),

    library: (params: Find & { offset?: number; limit: number }) => {
      const qs = new URLSearchParams();
      for (const [key, value] of Object.entries(params)) if (value) qs.set(key, String(value));
      return request<LibraryResponse>('GET', `/api/library?${qs.toString()}`);
    },

    detail: (titleId: number) => request<DetailResponse>('GET', `/api/detail/${titleId}`),
    /** Answers once the host settles background work after `since` (a held request, never a timer). */
    changes,
    /** Answers the count once it reaches a write's ticket: the work that write kicked has landed. */
    async reach(ticket: number): Promise<number> {
      let n = -1;
      while (n < ticket) n = (await changes(ticket - 1)).changes;
      return n;
    },
    detailMore: (titleId: number, rail: 'genre' | 'cast' | 'saga') =>
      request<{ items: TitleItem[] }>('GET', `/api/detail/${titleId}/more?rail=${rail}&media_kind=movie`),
    episodes: (titleId: number) =>
      request<{ episodes: EpisodeRef[]; up_next: EpisodeRef | null }>(
        'GET',
        `/api/episodes/${titleId}`,
      ),
    person: (name: string) => request<PersonDetail>('GET', `/api/person?name=${encodeURIComponent(name)}`),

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

    /** Lights the screen by `by`, a part of its whole range; the level it has then. */
    brightness: (by: number) => request<{ level: number }>('POST', '/api/brightness', { by }),

    /** Turns the system's sound by `by`, a part of its whole range; the level it has then. */
    volume: (by: number) => request<{ level: number }>('POST', '/api/volume', { by }),

    /** Gives the screen the user's own light back. */
    ownBrightness: () => request<unknown>('POST', '/api/brightness', {}),

    reportWatch: (
      sessionId: string,
      fileId: number,
      positionSecs: number,
      durationSecs: number,
      state: 'playing' | 'paused' | 'stopped',
    ) =>
      request<{ ok: boolean }>('POST', '/api/watch', {
        action: 'report',
        session_id: sessionId,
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
    queueTonight: (titleId: number) => request<{ ok: boolean }>('POST', '/api/tonight/queue', { title_id: titleId }),

    dismissReview: () => request<{ ok: boolean }>('POST', '/api/taste/dismiss-review', {}),

    stats: (days = 30) =>
      request<RecoStats>('GET', `/api/stats?days=${days}&tz=${localTzOffsetSecs()}`),
    recordLaunch: (titleId: number, surface: LaunchSurface) =>
      request<{ ok: boolean }>('POST', '/api/stats/launch', { title_id: titleId, surface }),
    /** Its page was read, or its trailer watched: what the recommendations learn from besides what is played. */
    recordInterest: (titleId: number, kind: 'detail_dwell' | 'trailer') =>
      request<{ ok: boolean }>('POST', '/api/stats/interest', { title_id: titleId, kind }),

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
    scanSources: (full = false) => request<{ started: boolean }>('POST', '/api/sources/scan', { full }),
    /** Asks every source what is new, and answers the count the library last moved at. */
    catchUp: () => request<{ library: number }>('POST', '/api/sources/catch-up'),

    plexPin: () => request<PlexLink>('POST', '/api/sources/plex/pin', {}),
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
    /** Shows a page in the system's browser, where the host has one (`capabilities.browser`). */
    openPage: (page: string) => request<{ ok: boolean }>('POST', '/api/open', { page }),

    liveList: () => request<LivePlaylist>('GET', '/api/live/list'),
    setLiveList: (address: string) => request<LivePlaylist>('POST', '/api/live/list', { address }),
    forgetLiveList: () => request<unknown>('DELETE', '/api/live/list'),
    /** With `wait`, answers once the guide under way has ended. */
    live: (wait = false) => request<LiveList>('GET', `/api/live${wait ? '?wait=1' : ''}`),
    /** From the one on now, for as long as the guide goes. */
    liveProgrammes: (id: string) =>
      request<{ programmes: (Programme & { summary: string | null })[] }>('GET', `/api/live/${id}`),
    liveFavourite: (id: string, on: boolean) =>
      request<{ ok: boolean }>('POST', `/api/live/${id}/favourite`, { on }),
    /** The programmes of some channels, at most 60, that run between two times. */
    liveGuide: (channels: string[], from: number, to: number) =>
      request<{ channels: Record<string, Programme[]> }>('GET', `/api/live/guide?from=${from}&to=${to}&channels=${channels.join()}`),
    liveFind: (words: string) => request<LiveFound>('GET', `/api/live/find?q=${encodeURIComponent(words)}`),
    /** A preview is not the channel watched last until `liveWatched` says so. */
    livePlay: (id: string, preview = false) =>
      request<Pick<PlayResponse, 'url' | 'session_id' | 'is_stitch_source'>>('POST', `/api/live/${id}/play`, { preview }),
    liveWatched: (id: string) => request<{ ok: boolean }>('POST', `/api/live/${id}/watched`),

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
    /** Where a file's intro, recap and credits run; a host may ask others over the network first. */
    skipMarks: (fileId: number) => request<SkipMark[]>('GET', `/api/skip/${fileId}`),
    /** The player saw the credits of a file nothing had timed. */
    creditsSeen: (fileId: number, from: number, to: number) =>
      request<unknown>('POST', `/api/skip/${fileId}`, { start_secs: from, end_secs: to }),
    /** How many lines of text a picture shows above its subtitles; fails on a host that reads none. */
    textLines: (picture: Blob) => request<{ lines: number }>('POST', '/api/text-lines', picture),
    trailer: (titleId: number) => request<PlayResponse>('POST', `/api/trailer/${titleId}`),
    playStats: (sessionId: string) =>
      request<PlayStatsResponse>('GET', `/api/play/${encodeURIComponent(sessionId)}/stats`),
    stop: (params: {
      sessionId?: string;
      fileId?: number;
      positionSecs?: number;
      durationSecs?: number;
    }) =>
      request<{ stopped: boolean; ticket: number }>('POST', '/api/stop', {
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

// An empty page can precede the first indexed titles. A cursor from that page
// also covers a scan finishing before the first wait reaches the host.
export function onIndexed(since: number, refresh: () => void) {
  let live = true;
  void (async () => {
    while (live) {
      const { changes } = await api.changes(since);
      if (changes > since) {
        if (live) refresh();
        return;
      }
    }
  })().catch(() => {});
  return () => { live = false; };
}
