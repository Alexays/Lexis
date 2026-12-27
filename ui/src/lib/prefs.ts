import type { ChapterInfo, Lang } from './types.ts';

export const SUBTITLE_SIZES = ['small', 'medium', 'large'] as const;
export const SUBTITLE_STYLES = ['outline', 'scrim', 'glass'] as const;
export const ZOOM_MODES = ['fit', 'fill', 'stretch'] as const;
export const PLAYBACK_SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2] as const;
export const SUBTITLE_OFFSET_STEP = 0.1;
const SUBTITLE_OFFSET_LIMIT = 10;

export type SubtitleSize = (typeof SUBTITLE_SIZES)[number];
export type SubtitleStyle = (typeof SUBTITLE_STYLES)[number];
export type ZoomMode = (typeof ZOOM_MODES)[number];

/** Display preferences of this device; track languages live in the host prefs. */
export interface PlayerPrefs {
  subtitleSize: SubtitleSize;
  subtitleStyle: SubtitleStyle;
  zoomMode: ZoomMode;
  playbackSpeed: number;
  /** The technical details of the playback, in the player's settings. */
  figures: boolean;
}

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const STORAGE_KEY = 'lexis.player.prefs';

function browserStorage(): StorageLike | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

function oneOf<T>(allowed: readonly T[], value: unknown, fallback: T): T {
  return allowed.includes(value as T) ? (value as T) : fallback;
}

export function loadPlayerPrefs(storage = browserStorage()): PlayerPrefs {
  let raw: Partial<PlayerPrefs> = {};
  try {
    raw = JSON.parse(storage?.getItem(STORAGE_KEY) ?? '{}') ?? {};
  } catch {
    // A corrupt entry falls back to the defaults.
  }
  return {
    subtitleSize: oneOf(SUBTITLE_SIZES, raw.subtitleSize, 'medium'),
    subtitleStyle: oneOf(SUBTITLE_STYLES, raw.subtitleStyle, 'outline'),
    zoomMode: oneOf(ZOOM_MODES, raw.zoomMode, 'fit'),
    playbackSpeed: oneOf(PLAYBACK_SPEEDS, raw.playbackSpeed, 1),
    figures: raw.figures === true,
  };
}

export function savePlayerPrefs(prefs: PlayerPrefs, storage = browserStorage()): void {
  try {
    storage?.setItem(STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Storage can be full or disabled: the choice then lasts for this session only.
  }
}

// Matroska and MP4 tag tracks with ISO 639-2 codes, sidecar files with ISO 639-1.
const ISO3_TO_ISO2: Record<string, string> = {
  eng: 'en', fra: 'fr', fre: 'fr', spa: 'es', deu: 'de', ger: 'de', ita: 'it', por: 'pt',
  nld: 'nl', dut: 'nl', jpn: 'ja', kor: 'ko', zho: 'zh', chi: 'zh', rus: 'ru', pol: 'pl',
  swe: 'sv', nor: 'no', nob: 'no', dan: 'da', fin: 'fi', ara: 'ar', tur: 'tr', heb: 'he',
  hin: 'hi', ukr: 'uk', ces: 'cs', cze: 'cs', ell: 'el', gre: 'el', ron: 'ro', rum: 'ro',
  hun: 'hu', tha: 'th', vie: 'vi', ind: 'id',
};

export function normalizeLangCode(raw: string | null | undefined): string {
  const primary = (raw ?? '').trim().toLowerCase().split(/[-_\s]/)[0] ?? '';
  return primary === 'und' ? '' : (ISO3_TO_ISO2[primary] ?? primary);
}

/** What a track's label says sets it apart from the plain one of its language. */
export const TRACK_KINDS = [
  [/forced|forc[ée]/i, 'track.forced'],
  [/\b(sdh|cc)\b|hearing|sourds|malentendant/i, 'track.sdh'],
  [/\bad\b|audio.?desc|descriptive/i, 'track.described'],
  [/comment/i, 'track.commentary'],
  [/\bvfq\b|qu[ée]b|canad/i, 'track.quebec'],
  [/\bvo\b|original/i, 'track.original'],
] as const;

/** Index of the track to take for `preferred`'s language: its plain one, else its first, or -1. */
export function matchPreferredTrack(
  tracks: ReadonlyArray<{ language: string; label: string }>,
  preferred: string,
): number {
  const target = normalizeLangCode(preferred);
  if (!target || target === 'off') return -1;
  const spoken = (t: { language: string }) => normalizeLangCode(t.language) === target;
  const plain = tracks.findIndex(
    (t) => spoken(t) && !TRACK_KINDS.some(([said, key]) => key !== 'track.original' && said.test(t.label)),
  );
  return plain !== -1 ? plain : tracks.findIndex(spoken);
}

/** Subtitles of a film's foreign passages alone. */
export const isForced = (track: { label: string }): boolean => TRACK_KINDS[0][0].test(track.label);

/** Index of the foreign passages' subtitles for a film heard in `language`, or -1. */
export function forcedTrack(tracks: ReadonlyArray<{ language: string; label: string }>, language: string): number {
  const heard = normalizeLangCode(language);
  return tracks.findIndex((t) => isForced(t) && heard !== '' && normalizeLangCode(t.language) === heard);
}

export function clampSubtitleOffset(seconds: number): number {
  const clamped = Math.max(-SUBTITLE_OFFSET_LIMIT, Math.min(SUBTITLE_OFFSET_LIMIT, seconds));
  return Math.round(clamped * 10) / 10 || 0;
}

export function formatSubtitleOffset(seconds: number, lang: Lang): string {
  const said = seconds.toLocaleString(lang, { minimumFractionDigits: 1, maximumFractionDigits: 1, signDisplay: 'exceptZero' });
  return `${said} s`;
}

export interface CueLike {
  startTime: number;
  endTime: number;
}

/**
 * Shifts every cue by `offset` from its original timing, kept in `originals`,
 * so repeated nudges never accumulate rounding and 0 restores the file's timing.
 */
export function applyCueTimingOffset(
  cues: ArrayLike<CueLike> | null | undefined,
  offset: number,
  originals: WeakMap<CueLike, CueLike>,
): void {
  for (let i = 0; i < (cues?.length ?? 0); i++) {
    const cue = cues![i];
    let orig = originals.get(cue);
    if (!orig) {
      orig = { startTime: cue.startTime, endTime: cue.endTime };
      originals.set(cue, orig);
    }
    // Millisecond rounding keeps float noise out of cue times; setting the end
    // first keeps start <= end while a cue moves later.
    const start = Math.max(0, Math.round((orig.startTime + offset) * 1000) / 1000);
    cue.endTime = Math.max(start + 0.05, Math.round((orig.endTime + offset) * 1000) / 1000);
    cue.startTime = start;
  }
}

/** Index of the chapter playing at `seconds`, or -1 before the first one. */
export function findCurrentChapterIndex(chapters: ReadonlyArray<ChapterInfo>, seconds: number): number {
  const ms = seconds * 1000 + 250;
  let current = -1;
  for (let i = 0; i < chapters.length && chapters[i].start_ms <= ms; i++) current = i;
  return current;
}

/** Next chapter, or for 'prev' the current chapter's start unless within its first 3 s. */
export function findAdjacentChapter(
  chapters: ReadonlyArray<ChapterInfo>,
  seconds: number,
  direction: 'prev' | 'next',
): ChapterInfo | null {
  if (direction === 'next') {
    return chapters.find((ch) => ch.start_ms > seconds * 1000 + 500) ?? null;
  }
  const idx = findCurrentChapterIndex(chapters, seconds);
  if (idx < 0) return chapters[0] ?? null;
  if (seconds - chapters[idx].start_ms / 1000 > 3) return chapters[idx];
  return chapters[Math.max(0, idx - 1)];
}

export interface TimeRangesLike {
  readonly length: number;
  start(index: number): number;
  end(index: number): number;
}

/** Seconds buffered contiguously ahead of `seconds`. */
export function computeBufferedAhead(ranges: TimeRangesLike, seconds: number): number {
  for (let i = 0; i < ranges.length; i++) {
    if (seconds >= ranges.start(i) - 0.5 && seconds <= ranges.end(i)) {
      return ranges.end(i) - seconds;
    }
  }
  return 0;
}
