import { translate } from './i18n.ts';
import type {
  EpisodeRef,
  HomeReason,
  Lang,
  SearchReason,
  TitleEvidence,
  TitleMedia,
  TonightCard,
} from './types.ts';

export function formatDuration(secs: number, lang: Lang): string {
  if (!Number.isFinite(secs) || secs <= 0) return '';
  const totalMins = Math.max(1, Math.round(secs / 60));
  const h = Math.floor(totalMins / 60);
  const m = totalMins % 60;
  if (h > 0 && m > 0) {
    return translate(lang, 'fmt.hoursMinutes', { h, m: String(m).padStart(2, '0') });
  }
  if (h > 0) {
    return lang === 'fr' ? `${h}h` : `${h}h`;
  }
  return translate(lang, 'fmt.minutes', { m: totalMins });
}

export function formatTimecode(secs: number): string {
  if (!Number.isFinite(secs) || secs < 0) return '0:00';
  const total = Math.floor(secs);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

export function formatEpisodeCode(
  season: number | null,
  episode: number | null,
  lang: Lang,
): string {
  if (season == null || episode == null) return '';
  return translate(lang, 'fmt.episodeCode', {
    s: String(season).padStart(2, '0'),
    e: String(episode).padStart(2, '0'),
  });
}

export function formatRelativeTime(unixSecs: number | null, lang: Lang, nowSecs = Math.floor(Date.now() / 1000)): string {
  if (!unixSecs) return translate(lang, 'settings.neverScanned');
  const diff = Math.max(0, nowSecs - unixSecs);
  if (diff < 60) return translate(lang, 'fmt.justNow');
  if (diff < 3600) return translate(lang, 'fmt.minutesAgo', { n: Math.floor(diff / 60) });
  if (diff < 86400) return translate(lang, 'fmt.hoursAgo', { n: Math.floor(diff / 3600) });
  return translate(lang, 'fmt.daysAgo', { n: Math.floor(diff / 86400) });
}

export function formatEndsAt(runtimeSecs: number, lang: Lang): string {
  if (!runtimeSecs || runtimeSecs <= 0) return '';
  const end = new Date(Date.now() + runtimeSecs * 1000);
  const formatted = end.toLocaleTimeString(lang === 'fr' ? 'fr-FR' : 'en-US', {
    hour: 'numeric',
    minute: '2-digit',
  });
  return translate(lang, 'tonight.endsAt', { time: formatted });
}

export function mediaBadges(media: TitleMedia | null): string[] {
  if (!media) return [];
  const badges: string[] = [];
  const res = media.video_resolution.toLowerCase();
  if (res === '4k' || res === '2160') badges.push('4K');
  else if (res === '1080') badges.push('1080p');
  else if (res === '720') badges.push('720p');
  else if (res === 'sd') badges.push('SD');

  const dr = media.dynamic_range.toLowerCase();
  if (dr === 'dolby_vision') badges.push('Dolby Vision');
  else if (dr === 'hdr10') badges.push('HDR10');
  else if (dr === 'hlg') badges.push('HLG');

  if (media.atmos) {
    badges.push('Atmos');
  } else if (media.audio_channels >= 8) {
    badges.push('7.1');
  } else if (media.audio_channels >= 6) {
    badges.push('5.1');
  } else if (media.audio_channels === 2) {
    badges.push('2.0');
  }

  if (media.video_codec) {
    badges.push(media.video_codec.toUpperCase());
  }
  return badges;
}

const MONTHS_EN = [
  'January', 'February', 'March', 'April', 'May', 'June',
  'July', 'August', 'September', 'October', 'November', 'December',
];
const MONTHS_FR = [
  'janvier', 'février', 'mars', 'avril', 'mai', 'juin',
  'juillet', 'août', 'septembre', 'octobre', 'novembre', 'décembre',
];

export function formatHomeReason(
  reason: HomeReason,
  lang: Lang,
): { title: string; subtitle?: string } {
  switch (reason.type) {
    case 'because_you_watched':
      return { title: translate(lang, 'row.becauseYouWatched', { title: reason.seed }) };
    case 'taste_facet':
      return { title: translate(lang, 'row.tasteFacet', { title: reason.leader }) };
    case 'sagas':
      return {
        title: translate(lang, 'row.sagas'),
        subtitle: translate(lang, 'row.sub.sagas'),
      };
    case 'with_actor':
      return { title: translate(lang, 'row.withActor', { name: reason.name }) };
    case 'by_director':
      return { title: translate(lang, 'row.byDirector', { name: reason.name }) };
    case 'genre_era':
      return {
        title: translate(lang, 'row.genreEra', { genre: reason.genre, decade: reason.decade }),
      };
    case 'recently_added':
      return {
        title: translate(lang, 'row.recentlyAdded'),
        subtitle: translate(lang, 'row.sub.recentlyAdded'),
      };
    case 'long_ago':
      return { title: translate(lang, 'row.longAgo') };
    case 'rediscovery':
      return { title: translate(lang, 'row.rediscovery') };
    case 'step_aside':
      return { title: translate(lang, 'row.stepAside') };
    case 'forgotten_gem':
      return {
        title: translate(lang, 'row.forgottenGem'),
        subtitle: translate(lang, 'row.sub.forgottenGem'),
      };
    case 'thread':
      return {
        title: translate(lang, 'row.thread', { title: reason.leader }),
        subtitle: translate(lang, 'row.sub.thread', { done: reason.done, total: reason.total }),
      };
    case 'season': {
      const key =
        reason.window === 'dec'
          ? 'row.seasonHolidays'
          : reason.window === 'oct'
            ? 'row.seasonOctober'
            : 'row.seasonSummer';
      return { title: translate(lang, key) };
    }
    case 'mood':
      return { title: translate(lang, `mood.${reason.key}`) };
    case 'on_this_day':
      if (reason.kind.kind === 'anniversary') {
        return { title: translate(lang, 'row.anniversary', { years: reason.kind.years }) };
      }
      return { title: translate(lang, 'row.yearAgo') };
    case 'retrospective':
      return { title: translate(lang, 'row.retrospective', { name: reason.name }) };
    case 'this_month': {
      const idx = Math.max(0, Math.min(11, reason.month - 1));
      const month = lang === 'fr' ? MONTHS_FR[idx] : MONTHS_EN[idx];
      return {
        title: translate(lang, 'row.thisMonth', { month }),
        subtitle: reason.leader ? translate(lang, 'row.sub.thisMonth', { title: reason.leader }) : undefined,
      };
    }
    case 'cine_club': {
      let subtitle: string | undefined;
      if (reason.theme.kind === 'keyword') subtitle = reason.theme.word;
      else if (reason.theme.kind === 'composer')
        subtitle = translate(lang, 'row.sub.clubComposer', { name: reason.theme.name });
      else if (reason.theme.kind === 'writer')
        subtitle = translate(lang, 'row.sub.clubWriter', { name: reason.theme.name });
      return { title: translate(lang, 'row.club'), subtitle };
    }
    case 'up_next':
      return { title: translate(lang, 'row.upNext') };
    case 'tonight':
      return { title: translate(lang, 'tonight.title') };
    case 'stage_shows':
      return { title: translate(lang, 'row.stageShows') };
    case 'watchlist':
      return { title: translate(lang, 'row.watchlist') };
    case 'popular':
      return {
        title: translate(lang, reason.series ? 'row.popularSeries' : 'row.popularFilms'),
      };
  }
}

export function formatEvidence(ev: TitleEvidence | null, lang: Lang): string {
  if (!ev) return '';
  switch (ev.kind) {
    case 'saga':
      return translate(lang, 'evidence.saga', { name: ev.name, done: ev.done });
    case 'director':
      return translate(lang, 'evidence.director', { name: ev.name, seen: ev.seen });
    case 'streak':
      return translate(lang, 'evidence.streak', { count: ev.count, leader: ev.leader });
    case 'crew':
      return translate(
        lang,
        ev.role === 'composer' ? 'evidence.crewComposer' : 'evidence.crewWriter',
        { name: ev.name, loved: ev.loved },
      );
    case 'vein':
      return translate(lang, 'evidence.vein', { leader: ev.leader });
    case 'actor':
      return translate(lang, 'evidence.actor', { name: ev.name, seen: ev.seen });
    case 'new_arrival':
      return translate(lang, 'evidence.newArrival');
    case 'acclaimed':
      return translate(lang, 'evidence.acclaimed', { score: ev.score.toFixed(1) });
    case 'rewatch': {
      const year = new Date(ev.last_watched_at * 1000).getFullYear();
      return ev.plays > 1
        ? translate(lang, 'evidence.rewatch', { plays: ev.plays, year })
        : translate(lang, 'evidence.rewatchOnce', { year });
    }
  }
}

export function formatSearchReason(reason: SearchReason, lang: Lang): string {
  switch (reason.kind) {
    case 'name':
      return '';
    case 'cast':
      return translate(lang, 'search.withActor', { name: reason.who });
    case 'director':
      return translate(lang, 'search.byDirector', { name: reason.who });
    case 'crew':
      return translate(lang, 'search.byCrew', { name: reason.who });
    case 'genre':
      return translate(lang, 'search.inGenre', { genre: reason.what });
    case 'episode': {
      const code = formatEpisodeCode(reason.season, reason.episode, lang);
      const label = code ? `${code} ${reason.name}`.trim() : reason.name;
      return translate(lang, 'search.inEpisode', { episode: label });
    }
  }
}

export function formatTonightReason(card: TonightCard, lang: Lang): string {
  if (card.resume_file_id != null && card.resume_position_secs > 0) {
    if (card.resume_season != null && card.resume_episode != null) {
      return translate(lang, 'tonight.reasonEpisode', {
        code: formatEpisodeCode(card.resume_season, card.resume_episode, lang),
      });
    }
    return translate(lang, 'tonight.reasonResume', {
      time: formatTimecode(card.resume_position_secs),
    });
  }
  if (card.role === 'gamble') {
    return translate(lang, 'tonight.reasonGamble');
  }
  if (card.role === 'familiar' && card.last_watched_at > 0) {
    const year = new Date(card.last_watched_at * 1000).getFullYear();
    return card.plays > 1
      ? translate(lang, 'tonight.reasonFamiliar', { count: card.plays, year })
      : translate(lang, 'tonight.reasonFamiliarOnce', { year });
  }
  if (card.seed) {
    return translate(lang, 'tonight.reasonSeed', { title: card.seed });
  }
  return '';
}

export function formatEpisodeLabel(ep: EpisodeRef, lang: Lang): string {
  const code = formatEpisodeCode(ep.season, ep.episode, lang);
  if (code && ep.title) return `${code} · ${ep.title}`;
  return ep.title || code || ep.name;
}

// In decimal units and the app's language, as the system's file sizes: "29.8 MB", "14,1 Go".
export function formatFileSize(bytes: number, lang: Lang): string {
  if (!bytes || bytes <= 0) return '';
  const units = ['kilobyte', 'megabyte', 'gigabyte', 'terabyte'];
  const step = Math.min(units.length, Math.max(1, Math.floor(Math.log10(bytes) / 3)));
  return new Intl.NumberFormat(lang, { style: 'unit', unit: units[step - 1], maximumFractionDigits: 1 }).format(
    bytes / 1000 ** step,
  );
}
