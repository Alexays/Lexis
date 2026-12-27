import type { Lang } from './types.ts';

export const SUBTITLE_SIZES = ['small', 'medium', 'large'] as const;
export const SUBTITLE_STYLES = ['outline', 'scrim', 'glass'] as const;
export const ZOOM_MODES = ['fit', 'fill', 'stretch'] as const;
export const PLAYBACK_SPEEDS = [0.75, 1, 1.25, 1.5, 2] as const;
export const SUBTITLE_OFFSET_STEP = 0.1;
const SUBTITLE_OFFSET_LIMIT = 10;

export type SubtitleSize = (typeof SUBTITLE_SIZES)[number];
export type SubtitleStyle = (typeof SUBTITLE_STYLES)[number];
export type ZoomMode = (typeof ZOOM_MODES)[number];

/** How the player shows a film on this device; the host keeps it with its own preferences. */
export interface PlayerPrefs {
  subtitleSize: SubtitleSize;
  subtitleStyle: SubtitleStyle;
  zoomMode: ZoomMode;
  playbackSpeed: number;
  /** The technical details of the playback, in the player's settings. */
  figures: boolean;
}

function oneOf<T>(allowed: readonly T[], value: unknown, fallback: T): T {
  return allowed.includes(value as T) ? (value as T) : fallback;
}

/** `raw` as the host holds it, what it lacks or this build does not know at its default. */
export function sanitizePlayerPrefs(raw: Partial<Record<keyof PlayerPrefs, unknown>> = {}): PlayerPrefs {
  return {
    subtitleSize: oneOf(SUBTITLE_SIZES, raw.subtitleSize, 'medium'),
    subtitleStyle: oneOf(SUBTITLE_STYLES, raw.subtitleStyle, 'outline'),
    zoomMode: oneOf(ZOOM_MODES, raw.zoomMode, 'fit'),
    playbackSpeed: oneOf(PLAYBACK_SPEEDS, raw.playbackSpeed, 1),
    figures: raw.figures === true,
  };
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

/** `names`, each after its first told apart by its place among those alike. */
export function numbered(names: string[]): string[] {
  return names.map((name, i) => {
    const before = names.slice(0, i).filter((n) => n === name).length;
    return before > 0 ? `${name} ${before + 1}` : name;
  });
}

/** What the host remembers of each track: its language, what sets it apart, its place among those alike. */
export function trackKeys(tracks: ReadonlyArray<{ language: string; label: string }>): string[] {
  return numbered(
    tracks.map(({ language, label }) => {
      // the original version is a plain track
      const kinds = TRACK_KINDS.filter(([said, key]) => key !== 'track.original' && said.test(label));
      return [normalizeLangCode(language) || 'und', ...kinds.map(([, key]) => key.slice('track.'.length))].join(' ');
    }),
  );
}

/** Index of the track `preferred` (a `trackKeys`, or a language) names, else its language's plain one, else its first, or -1. */
export function matchPreferredTrack(
  tracks: ReadonlyArray<{ language: string; label: string }>,
  preferred: string,
): number {
  const keys = trackKeys(tracks);
  const language = preferred && (normalizeLangCode(preferred) || 'und');
  const exact = [preferred, language].map((key) => keys.indexOf(key)).find((at) => at !== -1);
  return exact ?? keys.findIndex((key) => key.split(' ')[0] === language);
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
