import { withWords } from './i18n.ts';
import type { Lang } from './types.ts';

/** The words only live television says, loaded with it. */
export const WORDS = {
  en: {
    'live.featured': 'Featured',
    'live.all': 'All Channels',
    'live.mine': 'My Channels',
    'live.onNow': 'On Now',
    'live.tonight': 'Tonight',
    'live.until': 'until {time}',
    'live.span': '{from} to {to}',
    'live.next': 'Next: {title}',
    'live.keep': 'Add to My Channels',
    'live.drop': 'Remove from My Channels',
    'live.kept': '{name}: added to My Channels',
    'live.dropped': '{name}: removed from My Channels',
    'live.genre.all': 'All',
    'live.genre.film': 'Movies',
    'live.genre.series': 'Series',
    'live.genre.sport': 'Sports',
    'live.genre.kids': 'Kids',
    'live.genre.news': 'News',
    'live.earlier': 'Earlier',
    'live.later': 'Later',
    'live.guideLoading': 'The program guide is on its way',
    'live.channels': 'Channels',
    'live.soon': 'On Now and Tonight',
    'live.onAir': 'Live',
    'live.at.today': 'Today at {time}',
    'live.at.tonight': 'Tonight at {time}',
    'live.at.tomorrow': 'Tomorrow at {time}',
    'live.kind.film': 'Movie',
    'live.kind.series': 'Series',
    'live.kind.sport': 'Sports',
    'live.kind.kids': 'Kids',
    'live.kind.news': 'News',
    'live.untold': 'No program guide for this channel',
    'live.dead': 'This channel is not answering.',
    'live.deadPressed': 'Press to try again, or go up or down for another channel.',
    'live.deadTouched': 'Tap to try again, or swipe for another channel.',
  },
  fr: {
    'live.featured': "À l'affiche",
    'live.all': 'Toutes les chaînes',
    'live.mine': 'Mes chaînes',
    'live.onNow': 'En ce moment',
    'live.tonight': 'Ce soir',
    'live.until': "jusqu'à {time}",
    'live.span': '{from} à {to}',
    'live.next': 'Ensuite : {title}',
    'live.keep': 'Ajouter à Mes chaînes',
    'live.drop': 'Retirer de Mes chaînes',
    'live.kept': '{name} : ajoutée à Mes chaînes',
    'live.dropped': '{name} : retirée de Mes chaînes',
    'live.genre.all': 'Toutes',
    'live.genre.film': 'Films',
    'live.genre.series': 'Séries',
    'live.genre.sport': 'Sport',
    'live.genre.kids': 'Jeunesse',
    'live.genre.news': 'Infos',
    'live.earlier': 'Plus tôt',
    'live.later': 'Plus tard',
    'live.guideLoading': 'Le guide des programmes arrive',
    'live.channels': 'Chaînes',
    'live.soon': 'En ce moment et ce soir',
    'live.onAir': 'En direct',
    'live.at.today': "Aujourd'hui à {time}",
    'live.at.tonight': 'Ce soir à {time}',
    'live.at.tomorrow': 'Demain à {time}',
    'live.kind.film': 'Film',
    'live.kind.series': 'Série',
    'live.kind.sport': 'Sport',
    'live.kind.kids': 'Jeunesse',
    'live.kind.news': 'Infos',
    'live.untold': 'Pas de guide pour cette chaîne',
    'live.dead': 'Cette chaîne ne répond pas.',
    'live.deadPressed': 'Appuyez pour réessayer, ou allez en haut ou en bas pour une autre chaîne.',
    'live.deadTouched': 'Touchez pour réessayer, ou balayez pour une autre chaîne.',
  },
};

export const say = withWords(WORDS);

const clocks: Partial<Record<Lang, Intl.DateTimeFormat>> = {};

/** The hour of a time in unix seconds. */
export function clock(lang: Lang, secs: number): string {
  clocks[lang] ??= new Intl.DateTimeFormat(lang, { hour: 'numeric', minute: '2-digit' });
  return clocks[lang].format(secs * 1000);
}
