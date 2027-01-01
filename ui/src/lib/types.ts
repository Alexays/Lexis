import type { PlayerPrefs } from './prefs.ts';

export type Lang = 'en' | 'fr';
/** What the viewer chose: a language, or the one the browser prefers. */
export type LangChoice = Lang | 'system';

export type ApiMediaKind = 'movie' | 'show';
export type ApiVerdict = 'down' | 'up' | 'loved';
export type StepAsideReach = 'close' | 'default' | 'far';

export interface HostPrefs {
  language: LangChoice;
  subtitles_enabled: boolean;
  preferred_audio_lang: string;
  preferred_subtitle_lang: string;
  autoplay_next: boolean;
  skip_intro: boolean;
  /** Off, a Dolby Vision film is shown in HDR10. */
  dolby_vision: boolean;
  /** On, unwatched episodes blur their still and hide their title. */
  hide_spoilers: boolean;
  player: Partial<PlayerPrefs>;
}

export interface SourceInfo {
  id: string;
  module: string;
  name: string | null;
  detail: string;
  titles: number;
  files: number;
  last_scan: number | null;
  last_error: string | null;
}

export interface FieldInfo {
  key: string;
  kind: 'text' | 'path' | 'url' | 'secret';
  required: boolean;
}

export type SetupInfo =
  | { kind: 'fields'; fields: FieldInfo[] }
  | { kind: 'link' };

export interface SourceModuleInfo {
  id: string;
  glyph: string;
  setup: SetupInfo;
}

export interface PassProgress {
  total: number;
  described: number;
  linked: number;
  embedded: number;
}

export type PassPhase = 'idle' | 'describing' | 'linking' | 'embedding' | 'semantic' | 'done';

export type PassNote =
  | { kind: 'no_model' }
  | { kind: 'tmdb_silent' }
  | { kind: 'model_unusable'; msg: string };

export interface PassRun {
  phase: PassPhase;
  described: number;
  linked: number;
  embedded: number;
  semantic: number;
  note: PassNote | null;
}

export interface ScanProgress {
  sources_total: number;
  sources_done: number;
  current_source: string;
}

export interface BootstrapResponse {
  version: string;
  language: LangChoice;
  /** The title the system opened the app for, given once. */
  asked?: { title_id: number; play: boolean } | null;
  prefs: HostPrefs;
  step_aside_reach: StepAsideReach;
  tonight_passes: number;
  sources: SourceInfo[];
  /** A playlist of channels is kept: no source, and never among them. */
  live: boolean;
  source_modules: SourceModuleInfo[];
  has_tmdb_key: boolean;
  encoder: string;
  pass_progress: PassProgress;
  pass_run: PassRun;
  scan_progress: ScanProgress | null;
  /** The host's changes count a scan or a pass last moved the library at. */
  library: number;
  queued_writes: number;
  counts: { movies: number; shows: number };
  tmdb_attribution: string;
  health: { ok: boolean; active_playback: boolean };
  capabilities: { stitch: boolean; jitless: boolean; app_source: boolean; browser: boolean; search_bar: boolean };
}

export interface TitleItem {
  id: number;
  kind: ApiMediaKind;
  name: string;
  year: number | null;
  file_count: number;
  first_file_id: number | null;
}

export type DayKind =
  | { kind: 'anniversary'; years: number }
  | { kind: 'year_ago' };

export type ClubTheme =
  | { kind: 'keyword'; word: string }
  | { kind: 'composer'; name: string }
  | { kind: 'writer'; name: string };

export type HomeReason =
  | { type: 'because_you_watched'; seed: string; seed_id: number }
  | { type: 'taste_facet'; leader: string; leader_id: number }
  | { type: 'sagas' }
  | { type: 'with_actor'; name: string }
  | { type: 'by_director'; name: string }
  | { type: 'genre_era'; genre: string; decade: number }
  | { type: 'recently_added' }
  | { type: 'long_ago' }
  | { type: 'rediscovery' }
  | { type: 'step_aside' }
  | { type: 'season'; window: string }
  | { type: 'forgotten_gem'; seed: string }
  | { type: 'thread'; leader: string; done: number; total: number }
  | { type: 'mood'; key: string }
  | { type: 'on_this_day'; kind: DayKind }
  | { type: 'retrospective'; name: string }
  | { type: 'this_month'; month: number; leader: string }
  | { type: 'cine_club'; theme: ClubTheme; ends_at: number }
  | { type: 'up_next' }
  | { type: 'tonight' }
  | { type: 'stage_shows' }
  | { type: 'watchlist' }
  | { type: 'popular'; series: boolean };

export interface SagaPlace {
  name: string;
  position: number;
  size: number;
  watched: number;
}

export interface HomeRow {
  reason: HomeReason;
  items: TitleItem[];
  /** Opening it shows a title it does not carry. */
  more: boolean;
  places: SagaPlace[];
}

export interface QueueItem {
  item: TitleItem;
  resume_file_id: number | null;
  position_secs: number;
  duration_secs: number;
  season: number | null;
  episode: number | null;
  episode_name: string;
  /** The episode was seen before: it is being watched again. */
  watched: boolean;
  /** The file of the title seen last. */
  seen_file_id: number | null;
}

export type TonightRole = 'familiar' | 'safe_bet' | 'gamble';

export interface TonightCard {
  item: TitleItem;
  role: TonightRole;
  seed: string;
  runtime_secs: number;
  episode: boolean;
  closeness: number;
  resume_file_id: number | null;
  resume_position_secs: number;
  resume_season: number | null;
  resume_episode: number | null;
  plays: number;
  last_watched_at: number;
}

export interface TonightGap {
  role: TonightRole;
  reason: 'no_time' | 'exhausted';
}

export interface TonightTrio {
  cards: TonightCard[];
  more: TitleItem[];
  bedtime_minutes: number;
  passes_left: number;
  gaps: TonightGap[];
  afternoon: boolean;
}

export interface HomeResponse {
  scan_changes: number | null;
  rows: HomeRow[];
  tonight: TonightTrio | null;
  /** When the evening it was read for is over, or the next one starts, in unix seconds. */
  until: number;
  queue: QueueItem[];
  queue_more: boolean;
  review: TitleItem[];
  artwork_settled: number;
  /** The host's changes count this home was read at. */
  changes: number;
}

/** What the viewer feels like; what is absent is not asked. */
export interface Find {
  kind?: ApiMediaKind;
  mood?: string;
  genre?: string;
  /** The first letter of the name. */
  initial?: string;
  unwatched?: boolean;
  max_minutes?: number;
}

export interface LibraryResponse {
  scan_changes: number | null;
  total: number;
  items: TitleItem[];
  /** With the first page of a kind: what else can be asked of it. */
  genres?: string[];
  moods?: string[];
}

export interface CastCredit {
  person_id: number;
  name: string;
  character: string;
}

export interface TitleScore {
  value: number;
  source: string;
}

export interface TitleMedia {
  video_resolution: string;
  video_codec: string;
  dynamic_range: string;
  audio_codec: string;
  audio_channels: number;
  atmos: boolean;
  audio_languages: string[];
  subtitle_languages: string[];
}

export interface TitleVersion {
  file_id: number;
  edition: string;
  size_bytes: number;
  runtime_secs: number;
  media: TitleMedia;
}

export interface TitleDetail {
  overview: string | null;
  genres: string[];
  cast: CastCredit[];
  has_poster: boolean;
  tmdb_id: number | null;
  watched: boolean;
  plays: number;
  in_watchlist: boolean;
  resume_file_id: number | null;
  resume_position_secs: number;
  resume_duration_secs: number;
  runtime_secs: number;
  directors: CastCredit[];
  writers: CastCredit[];
  composers: CastCredit[];
  critics: TitleScore | null;
  audience: TitleScore | null;
  scores: (TitleScore & { kind: 'critic' | 'audience' })[];
  media: TitleMedia | null;
  verdict: ApiVerdict | null;
  tones: string[];
  versions: TitleVersion[];
}

export interface EpisodeRef {
  file_id: number;
  title_id: number;
  name: string;
  title: string;
  summary: string;
  season: number | null;
  episode: number | null;
  year: number | null;
  watched: boolean;
  resume_position_secs: number;
  resume_duration_secs: number;
  runtime_secs: number;
}

export type TitleEvidence =
  | { kind: 'saga'; name: string; done: number }
  | { kind: 'director'; name: string; seen: number }
  | { kind: 'streak'; leader: string; count: number }
  | { kind: 'crew'; role: 'composer' | 'writer'; name: string; loved: string }
  | { kind: 'vein'; leader: string }
  | { kind: 'actor'; name: string; seen: number }
  | { kind: 'new_arrival' }
  | { kind: 'acclaimed'; score: number }
  | { kind: 'rewatch'; plays: number; last_watched_at: number };

export interface TitleTasteInfo {
  leader_id: number;
  leader: string;
  affinity: number;
  rejected: string;
}

export interface DetailResponse {
  /** The host's settled-work count when this was read: what `api.changes` waits past. */
  changes: number;
  item: TitleItem;
  detail: TitleDetail;
  episodes: EpisodeRef[];
  up_next: EpisodeRef | null;
  /** When a series was last watched, in unix seconds. */
  left_at: number | null;
  after_this: TitleItem | null;
  evidence: TitleEvidence | null;
  similar: TitleItem[];
  taste: TitleTasteInfo | null;
  /** Whether its server lists a trailer of it. */
  trailer: boolean;
  /** More of it is being asked for: `changes` moves once it lands. */
  pending: boolean;
}

export interface PersonDetail {
  person_id: number;
  name: string;
  acted_in: TitleItem[];
  directed: TitleItem[];
  wrote: TitleItem[];
  scored: TitleItem[];
}

export type SearchReason =
  | { kind: 'name' }
  | { kind: 'cast'; who: string }
  | { kind: 'director'; who: string }
  | { kind: 'crew'; who: string }
  | { kind: 'genre'; what: string }
  | { kind: 'episode'; name: string; season: number | null; episode: number | null };

export interface SearchHit {
  item: TitleItem;
  reason: SearchReason;
}

export interface SearchResults {
  hits: SearchHit[];
  relaxed: boolean;
}

export interface AskFilters {
  max_minutes: number | null;
  kind: ApiMediaKind | null;
  unseen: boolean;
  rewatch: boolean;
  decade: number | null;
  people: string[];
  mood: string | null;
  tonight: boolean;
  text: string;
}

export interface AskResult {
  filters: AskFilters;
  items: TitleItem[];
}

export interface SurfaceStat {
  surface: string;
  detail: string;
  launched: number;
  finished: number;
}

export interface RecoStats {
  launches: number;
  finished: number;
  surfaces: SurfaceStat[];
  trio_evenings: number;
  trio_accepted: number;
  median_decision_secs: number | null;
  deferrals_per_evening: number;
}

export interface SourcesResponse {
  changes: number;
  sources: SourceInfo[];
  modules: SourceModuleInfo[];
  scan_progress: ScanProgress | null;
  pass_progress: PassProgress;
  pass_run: PassRun;
  has_tmdb_key: boolean;
  encoder: string;
  queued_writes: number;
}

export interface PlexChoice {
  id: string;
  name: string;
  detail: string;
  reachable: boolean;
  nearby: boolean;
}

/** The code to enter, the page that takes it with it filled in, and that page as a QR code. */
export interface PlexLink {
  code: string;
  page: string;
  handle: string;
  qr: { size: number; path: string } | null;
}

export interface PlexPollResponse {
  state: 'waiting' | 'linked' | 'expired';
  choices_ready: boolean;
  choices: PlexChoice[];
}

/** `apiKey`, when set, signs in in place of `password`. */
export interface AddJellyfinParams {
  serverUrl: string;
  username: string;
  password: string;
  apiKey?: string;
}

export interface SkipWindow {
  start_ms: number;
  end_ms: number;
  start_secs: number;
  end_secs: number;
}

export interface SkipMark {
  kind: 'intro' | 'recap' | 'credits';
  start_secs: number;
  end_secs: number;
}

export interface SubtitleTrackInfo {
  id: string;
  label: string;
  lang: string;
  url: string;
}

export interface PlayStatsResponse {
  bytes_read: number;
}

export interface PlayResponse {
  url: string;
  session_id: string;
  file_size: number;
  is_stitch_source: boolean;
  title_id: number;
  /** None for a trailer: nothing is reported on it. */
  file_id: number | null;
  title: string;
  subtitle: string | null;
  duration_ms: number;
  resume_ms: number;
  /** Set by the app, not the host: where to start, exactly (0 from the start, a retry where it failed). */
  start_ms?: number;
  intro: SkipWindow | null;
  recap: SkipWindow | null;
  credits: SkipWindow | null;
  skip_marks: SkipMark[];
  next_episode: EpisodeRef | null;
  subtitles?: SubtitleTrackInfo[];
  preferred_audio_lang?: string;
  /** A `trackKeys`, `off` when the user turned subtitles off. */
  preferred_subtitle_lang?: string;
  media: TitleMedia | null;
}

export type LaunchSurface =
  | { surface: 'tonight_safe' }
  | { surface: 'tonight_gamble' }
  | { surface: 'tonight_familiar' }
  | { surface: 'tonight_more' }
  | { surface: 'queue' }
  | { surface: 'home_row'; reason: HomeReason }
  | { surface: 'detail' }
  | { surface: 'search' }
  | { surface: 'person' }
  | { surface: 'library' }
  | { surface: 'surprise' }
  | { surface: 'ask' }
  | { surface: 'review' }
  | { surface: 'other' };

export type GuideState = 'none' | 'loading' | 'ready' | 'failed';

/** The playlist kept, for Settings: `host` is all it ever says of the address. */
export interface LivePlaylist {
  host: string;
  channels: number;
  read_at: number;
  error: string | null;
  guide: GuideState;
}

/** Times are unix seconds. */
export type ProgrammeGenre = 'film' | 'series' | 'sport' | 'kids' | 'news';

export interface Programme {
  title: string;
  start: number;
  stop: number;
  genre: ProgrammeGenre | null;
  /** Whether a picture of it may be had: `artworkUrl('programme', `${channel}/${start}`)`, which may still find none. */
  picture: boolean;
}

export interface Channel {
  id: string;
  number: number;
  name: string;
  group: string | null;
  favourite: boolean;
  logo: boolean;
  now: Programme | null;
  next: Programme | null;
}

export interface LiveList {
  /** In the order of their numbers, which is the one they are zapped in. */
  channels: Channel[];
  /** The channel watched last. */
  last: string | null;
  /** When the first `now` ends or the first `next` starts: the list is read again then. */
  until: number | null;
  guide: GuideState;
}

/** What the words of a search find of live television: the programmes on now first, then those to come. */
export interface LiveFound {
  channels: Channel[];
  programmes: { channel: Channel; programme: Programme }[];
}

/** A programme the guide opens on. */
export interface LiveAim {
  id: string;
  start: number;
}

export type TopTab = 'home' | 'live' | 'find' | 'settings';

export type Route =
  | { name: Exclude<TopTab, 'live'> }
  /** Pushed over a search, its guide opens on a programme. */
  | { name: 'live'; aim?: LiveAim }
  | { name: 'stats' }
  | { name: 'detail'; titleId: number; surface?: LaunchSurface }
  | { name: 'person'; personName: string }
  | { name: 'row'; title: string; reason: HomeReason };
