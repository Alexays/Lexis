// A screen mounted alone in a real browser, its API answered by the test server.
import { mount, unmount } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import '../../src/lib/theme.css';
import { api } from '../../src/lib/api.ts';
import { attachSpatialNavigation, levelBack } from '../../src/lib/focus.ts';
import { loadCatalog } from '../../src/lib/i18n.ts';
import { spoilers } from '../../src/lib/spoilers.svelte.ts';
import App from '../../src/App.svelte';
import Search from '../../src/components/Search.svelte';
import TopNav from '../../src/components/TopNav.svelte';
import DetailScreen from '../../src/screens/DetailScreen.svelte';
import FindScreen from '../../src/screens/FindScreen.svelte';
import PersonScreen from '../../src/screens/PersonScreen.svelte';

// a level of the app's stack, as App holds a pushed screen: Back (counted in window.backs) when it has nothing to focus
function level() {
  const at = document.body.appendChild(document.createElement('div'));
  levelBack(at, { label: 'Back', onBack: () => (window as unknown as { backs: number }).backs++, shown: true });
  return at;
}

// the player and Settings load on demand, as the app loads them, so a test can fail their chunk
const screen = new URLSearchParams(location.search).get('screen');
// a television: nothing points at the page
if (new URLSearchParams(location.search).has('remote')) {
  const real = window.matchMedia.bind(window);
  window.matchMedia = (q) => real(/hover|pointer/.test(q) ? 'not all' : q);
  // its styles too, each as it is read
  const unpoint = () => {
    for (const { media } of [...document.styleSheets].flatMap((sheet) => [...sheet.cssRules]).filter((rule) => rule instanceof CSSMediaRule))
      if (/hover|pointer/.test(media.mediaText)) media.mediaText = media.mediaText.replace(/\((any-)?(hover|pointer): \w+\)/g, '(width < 0)');
  };
  unpoint();
  new MutationObserver(unpoint).observe(document.head, { childList: true });
}
spoilers.hide = !new URLSearchParams(location.search).has('spoilers');
if (screen === 'app') {
  mount(App, { target: document.body });
} else if (screen === 'find') {
  const lang = new URLSearchParams(location.search).get('lang') === 'fr' ? 'fr' : 'en';
  await loadCatalog(lang);
  mount(FindScreen, { target: document.body, props: { lang, onOpenTitle: () => {} } });
} else if (screen === 'bar') {
  mount(TopNav, { target: document.body, props: { lang: 'en', activeTab: 'home', onSelectTab: () => {} } });
  document.body.insertAdjacentHTML('beforeend', '<button type="button" id="below" style="margin:400px 0 0 200px">Below</button>');
} else if (screen === 'detail') {
  const qs = new URLSearchParams(location.search);
  const props = { lang: 'en' as const, titleId: Number(qs.get('title') ?? 1), onChanged: () => {}, onPlay: () => {}, onOpenTitle: () => {}, onOpenPerson: () => {}, onTrailer: () => {} };
  mount(DetailScreen, { target: level(), props });
} else if (screen === 'row') {
  const { default: RowScreen } = await import('../../src/screens/RowScreen.svelte');
  mount(RowScreen, { target: level(), props: { lang: 'en', title: 'Saga', reason: { type: 'watchlist' }, onOpenTitle: () => {} } });
} else if (screen === 'live') {
  const { default: LiveScreen } = await import('../../src/screens/LiveScreen.svelte');
  const query = new URLSearchParams(location.search);
  const lang = query.get('lang') === 'fr' ? 'fr' : 'en';
  await loadCatalog(lang);
  // the channels pressed land in window.watched, those asked for behind it in window.behind, and window.watching(on)
  // covers the screen or gives it back
  const watched: string[] = [];
  const behind: (string | null)[] = [];
  const props = new SvelteMap<string, boolean>([['playing', false]]);
  Object.assign(window, { watched, behind, watching: (on: boolean) => props.set('playing', on) });
  mount(TopNav, { target: document.body, props: { lang, live: true, activeTab: 'live', onSelectTab: () => {} } });
  mount(LiveScreen, { target: level(), props: { lang, behind: null, onPlay: ({ id }) => watched.push(id), onPreview: (c) => behind.push(c?.id ?? null), get playing() { return props.get('playing')!; } } });
} else if (screen === 'channel') {
  const { default: LivePlayer } = await import('../../src/screens/LivePlayer.svelte');
  const query = new URLSearchParams(location.search);
  const lang = query.get('lang') === 'fr' ? 'fr' : 'en';
  await loadCatalog(lang);
  const { channels } = await api.live();
  // leaving it takes it away, as the app does, and is counted in window.exits
  const onClose = () => {
    (window as unknown as { exits: number }).exits++;
    void unmount(player);
  };
  const player = mount(LivePlayer, { target: document.body, props: { lang, channel: channels[Number(query.get('at') ?? 5)], full: true, onClose } });
  Object.assign(window, { exits: 0 });
} else if (screen === 'person') {
  mount(PersonScreen, { target: level(), props: { lang: 'en', personName: new URLSearchParams(location.search).get('person') ?? 'Ann Example', onOpenTitle: () => {} } });
} else if (screen === 'search') {
  const query = new URLSearchParams(location.search);
  const lang = query.get('lang') === 'fr' ? 'fr' : 'en';
  await loadCatalog(lang);
  // with a playlist, the channels pressed land in window.watched
  const live = query.has('live');
  const watched: string[] = [];
  Object.assign(window, { watched });
  mount(TopNav, { target: document.body, props: { lang, live, activeTab: 'find', onSelectTab: () => {} } });
  mount(Search, { target: document.body, props: { lang, searchBar: query.has('bar'), onOpenTitle: () => {}, onPlayChannel: live ? ({ id }) => watched.push(id) : undefined, onClose: () => {} } });
} else if (screen === 'stats') {
  const { default: StatsScreen } = await import('../../src/screens/StatsScreen.svelte');
  mount(StatsScreen, { target: level(), props: { lang: 'en' } });
} else if (screen === 'settings') {
  const onOpenStats = () => (window as unknown as { stats: number }).stats++;
  // a host following the system's language; the choices made land in window.picked
  const system = new URLSearchParams(location.search).has('system');
  // no source yet, the tab the first one added opens in window.landed
  const empty = new URLSearchParams(location.search).has('empty');
  const bootstrap = system || empty ? ({ language: 'system', step_aside_reach: 'default', prefs: { language: 'system', dolby_vision: true, hide_spoilers: true }, sources: empty ? [] : [{}], capabilities: { browser: new URLSearchParams(location.search).has('browser') } } as never) : null;
  const onSelectTab = (tab: string) => ((window as unknown as { landed?: string }).landed = tab);
  const onChangeLang = (l: string) => (window as unknown as { picked: string[] }).picked.push(l);
  const props = { lang: 'en' as const, bootstrap, onChangeLang, onRefreshBootstrap: async () => {}, onOpenStats, onSelectTab };
  const { default: SettingsScreen } = await import('../../src/screens/SettingsScreen.svelte');
  mount(SettingsScreen, { target: document.body, props });
} else if (screen === 'player') {
  const session = {
    url: '/media/none.mkv',
    session_id: 's',
    file_size: 0,
    is_stitch_source: false,
    title_id: 1,
    file_id: 1,
    title: 'Film 001',
    subtitle: null,
    duration_ms: 120_000,
    resume_ms: 0,
    intro: null,
    recap: null,
    credits: null,
    skip_marks: [],
    next_episode: null,
    media: null,
    // a red, green, blue then white second, or two minutes
    ...(new URLSearchParams(location.search).has('clip') && {
      url: `/tests/browser/${new URLSearchParams(location.search).has('long') ? 'long' : 'clip'}.webm`,
      intro: new URLSearchParams(location.search).has('intro') ? { start_secs: 0, end_secs: 2 } : null,
    }),
  };
  const query = new URLSearchParams(location.search);
  const next = { file_id: 3, title_id: 1, name: 'Show', title: 'Third', summary: '', season: 1, episode: 3, year: null, watched: false, resume_position_secs: 0, resume_duration_secs: 0, runtime_secs: 2940 };
  // an episode of a series with another after it, its credits from the first minute
  if (query.has('episode')) {
    Object.assign(session, { url: '/tests/browser/long.webm', title: 'Show', subtitle: 'S01E02 - Second', file_id: 2, next_episode: next, credits: { start_secs: 60, end_secs: 120 } });
    Object.assign(session, { preferred_audio_lang: 'en', preferred_subtitle_lang: query.get('read') ?? 'fr' });
    const tracks = [['fr', 'VF'], ['en', 'VO'], ['en', 'Commentary']].map(([language, label], i) => ({ language, label, enabled: i === 0 }));
    Object.defineProperty(HTMLVideoElement.prototype, 'audioTracks', { get: () => tracks });
    Object.assign(window, { subtitled: () => ['Forced', 'Full'].map((label) => document.querySelector('video')?.addTextTrack('subtitles', label, 'fr')) });
  }
  const played: number[] = [];
  Object.assign(window, { played, exits: 0 });
  const onClose = () => (window as unknown as { exits: number }).exits++;
  const { default: PlayerScreen } = await import('../../src/screens/PlayerScreen.svelte');
  // a retry lands in window.retries, the position asked for
  const onRetry = (at: number) => (window as unknown as { retries: number[] }).retries.push(at);
  mount(PlayerScreen, { target: document.body, props: { lang: 'en', session, jitless: false, onPlayNext: (_: number, file: number) => played.push(file), onRetry, onClose } });
}
// counts the presses that reached the screen's back
Object.assign(window, { backs: 0, stats: 0, picked: [], retries: [] });
if (screen !== 'app') attachSpatialNavigation({
  onBack: () => {
    (window as unknown as { backs: number }).backs++;
    return false;
  },
  isPlayerOpen: () => screen === 'player' || screen === 'channel',
  onPlay: () => {},
});
