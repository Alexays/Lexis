export type Lang = 'en' | 'fr';
/** What the viewer chose: a language, or the one the browser prefers. */
export type LangChoice = Lang | 'system';

export type ApiMediaKind = 'movie' | 'show';
export type LibrarySort = 'name' | 'year' | 'recently_added';
export type ApiVerdict = 'down' | 'up' | 'loved';
export type StepAsideReach = 'close' | 'default' | 'far';

export interface HostPrefs {
  language: LangChoice;
  subtitles_enabled: boolean;
  preferred_audio_lang: string;
  preferred_subtitle_lang: string;
  autoplay_next: boolean;
  skip_intro: boolean;
  audio_route: 'system' | 'decoded';
  upscaling: boolean;
  neural_upscaling: boolean;
  dolby_vision: boolean;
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
  prefs: HostPrefs;
  step_aside_reach: StepAsideReach;
  tonight_passes: number;
  sources: SourceInfo[];
  source_modules: SourceModuleInfo[];
  has_tmdb_key: boolean;
  encoder: string;
  pass_progress: PassProgress;
  pass_run: PassRun;
  scan_progress: ScanProgress | null;
  queued_writes: number;
  counts: { movies: number; shows: number };
  tmdb_attribution: string;
  health: { ok: boolean; active_playback: boolean };
  capabilities: { stitch: boolean; jitless: boolean; app_source: boolean };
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
}

export interface MoodShelf {
  key: string;
  title_ids: number[];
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

export interface EveningState {
  together: boolean;
  window_minutes: number | null;
  passes_left: number;
  mood: string | null;
  guest_id: number | null;
}

export interface Duel {
  left: TonightCard;
  right: TonightCard;
}

export interface HomeResponse {
  rows: HomeRow[];
  tonight: TonightTrio | null;
  evening: EveningState | null;
  queue: QueueItem[];
  moods: MoodShelf[];
  review: TitleItem[];
  library_changed: boolean;
  artwork_settled: number;
  /** The host's changes count this home was read at. */
  changes: number;
}

export interface TonightResponse {
  trio: TonightTrio | null;
  evening: EveningState | null;
  passes_budget: number;
}

export interface Guest {
  id: number;
  name: string;
}

export interface DuoResponse {
  guests: Guest[];
  deck: TitleItem[];
}

export interface LibraryLetter {
  letter: string;
  offset: number;
}

export interface LibraryFacets {
  genres: string[];
  min_year: number | null;
  max_year: number | null;
}

export interface LibraryResponse {
  kind: ApiMediaKind;
  sort: LibrarySort;
  offset: number;
  limit: number;
  total: number;
  items: TitleItem[];
  letters: LibraryLetter[];
  facets: LibraryFacets | null;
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
  after_this: TitleItem | null;
  evidence: TitleEvidence | null;
  similar: TitleItem[];
  taste: TitleTasteInfo | null;
  trailer: { state: string; youtube_key?: string } | null;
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

export interface ProfileFacet {
  leader_id: number;
  leader: string;
  share: number;
  genres: string[];
  keywords: string[];
  directors: string[];
  decade_from: number;
  decade_to: number;
  tones: string[];
}

export interface TasteProfile {
  facets: ProfileFacet[];
  avoid: string[];
}

export interface ApiTasteFacet {
  leader_id: number;
  leader: string;
  weight: number;
  muted: boolean;
  shift: number | null;
}

export interface ApiTasteEvent {
  at: number;
  kind: 'finished' | 'verdict' | 'deferred' | 'queued';
  title: string;
}

export interface TasteResponse {
  profile: TasteProfile;
  facets: ApiTasteFacet[];
  ledger: ApiTasteEvent[];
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

export interface ChapterInfo {
  title: string;
  start_ms: number;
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
  file_id: number;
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
  chapters?: ChapterInfo[];
  preferred_audio_lang?: string;
  /** `off` when the user turned subtitles off. */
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
  | { surface: 'duo' }
  | { surface: 'this_or_that' }
  | { surface: 'surprise' }
  | { surface: 'ask' }
  | { surface: 'review' }
  | { surface: 'other' };

export type TopTab = 'search' | 'home' | 'movies' | 'series' | 'watchlist' | 'settings';

export type Route =
  | { name: TopTab }
  | { name: 'taste' | 'stats' }
  | { name: 'detail'; titleId: number; surface?: LaunchSurface }
  | { name: 'person'; personId?: number; personName: string }
  | { name: 'row'; title: string; reason: HomeReason };
