import { languageName, trackNames } from './format.ts';
import { translate } from './i18n.ts';
import { matchPreferredTrack, normalizeLangCode } from './prefs.ts';
import type { Lang } from './types.ts';

interface Track {
  label: string;
  language: string;
}

/** A way to hear and read a film, as one sentence; `audio` and `subtitle` are places in the lists given. */
export interface LanguageChoice {
  audio: number;
  /** Null for no subtitles. */
  subtitle: number | null;
  title: string;
  /** The title in a list of settings, without its preposition. */
  short: string;
  detail: string;
  current: boolean;
}

/** The viewer's own language, the original one read in it, the original alone, and what plays if it is none of them. */
export function languageChoices(
  audio: ReadonlyArray<Track & { enabled: boolean }>,
  subtitles: ReadonlyArray<Track & { showing: boolean }>,
  lang: Lang,
): LanguageChoice[] {
  const codes = audio.map((t) => normalizeLangCode(t.language));
  const known = new Set(codes.filter(Boolean));
  const labelled = codes[audio.findIndex((t) => /\bvo\b|original/i.test(t.label))];
  const original = labelled || [...known].find((c) => c !== lang) || codes[0] || '';
  // two languages, one the viewer's: the other is the film's; past that only a label tells it from a dub
  const sure = !!labelled || (known.size === 2 && known.has(lang));

  const on = audio.findIndex((t) => t.enabled);
  const read = subtitles.findIndex((t) => t.showing);
  const spokenNow = codes[on] ?? '';
  const readNow = read < 0 ? null : normalizeLangCode(subtitles[read].language);

  const wanted: [string, string | null][] = original === lang ? [[lang, null], [lang, lang]] : [[lang, null], [original, lang], [original, null]];
  const rows = wanted.filter(
    ([voice, text]) =>
      (audio.length === 0 ? voice === original : codes.includes(voice)) &&
      (text === null || matchPreferredTrack(subtitles, text) !== -1),
  );
  const now = ([voice, text]: [string, string | null]) => voice === spokenNow && text === readNow;
  if (!rows.some(now)) rows.push([spokenNow, readNow]);

  return rows.map((row) => {
    const [voice, text] = row;
    const current = now(row);
    const name = languageName(voice, lang);
    const unnamed = trackNames(audio, lang)[on] ?? translate(lang, 'player.noTracks');
    const said = (base: string) => {
      if (text === null) return base;
      const language = languageName(text, lang);
      return translate(lang, language ? 'player.subtitledIn' : 'player.withSubtitles', { voice: base, language });
    };
    return {
      audio: current ? on : matchPreferredTrack(audio, voice),
      subtitle: text === null ? null : current ? read : matchPreferredTrack(subtitles, text),
      title: said(name ? translate(lang, 'player.inLanguage', { language: name }) : unnamed),
      short: said(name ? name[0].toUpperCase() + name.slice(1) : unnamed),
      detail:
        text !== null
          ? sure && voice === original ? translate(lang, 'player.originalVersion') : ''
          : translate(lang, voice === lang && original !== lang ? 'player.dubbed' : 'player.noSubtitles'),
      current,
    };
  });
}
