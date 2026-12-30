import { withWords } from './i18n.ts';
import type { Lang } from './types.ts';

/** The words only live television says, loaded with it. */
export const WORDS = {
  en: {
    'live.favourites': 'Favorites',
    'live.others': 'Other Channels',
    'live.until': 'until {time}',
    'live.next': 'Next: {title}',
    'live.after': 'Up Next',
    'live.keep': 'Add to Favorites',
    'live.drop': 'Remove from Favorites',
    'live.guideLoading': 'The program guide is on its way',
    'live.channels': 'Channels',
  },
  fr: {
    'live.favourites': 'Favoris',
    'live.others': 'Autres chaînes',
    'live.until': "jusqu'à {time}",
    'live.next': 'Ensuite : {title}',
    'live.after': 'À suivre',
    'live.keep': 'Ajouter aux favoris',
    'live.drop': 'Retirer des favoris',
    'live.guideLoading': 'Le guide des programmes arrive',
    'live.channels': 'Chaînes',
  },
};

export const say = withWords(WORDS);

const clocks: Partial<Record<Lang, Intl.DateTimeFormat>> = {};

/** The hour of a time in unix seconds. */
export function clock(lang: Lang, secs: number): string {
  clocks[lang] ??= new Intl.DateTimeFormat(lang, { hour: 'numeric', minute: '2-digit' });
  return clocks[lang].format(secs * 1000);
}
