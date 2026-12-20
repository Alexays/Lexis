<script lang="ts">
  import { api } from './lib/api.ts';
  import { loadCatalog, translate } from './lib/i18n.ts';
  import { tick } from 'svelte';
  import { attachSpatialNavigation, levelBack } from './lib/focus.ts';
  import type {
    BootstrapResponse,
    HomeReason,
    Lang,
    LangChoice,
    LaunchSurface,
    PlayResponse,
    Route,
    TopTab,
  } from './lib/types.ts';
  import TopNav from './components/TopNav.svelte';
  import DetailScreen from './screens/DetailScreen.svelte';
  import HomeScreen from './screens/HomeScreen.svelte';
  import LibraryScreen from './screens/LibraryScreen.svelte';
  import PersonScreen from './screens/PersonScreen.svelte';
  import RowScreen from './screens/RowScreen.svelte';
  import SearchScreen from './screens/SearchScreen.svelte';
  import TasteScreen from './screens/TasteScreen.svelte';

  let bootstrap = $state<BootstrapResponse | null>(null);
  let lang = $state<Lang>('en');
  let activeTab = $state<TopTab>('home');
  let playSession = $state<PlayResponse | null>(null);
  let playErrorToast = $state('');
  // a screen's chunk that did not load (a host updated under the page, a dropped link): said in words,
  // and asked for again on the next press
  let chunkFailed = $state(false);
  // the newest count of host changes a write answered: screens holding older data read it again
  let changes = $state(0);

  // What the first screen does not draw comes when asked: Settings with its Stats as they open, the
  // player once the first screen is idle, so a Play rarely waits for it.
  let SettingsScreen = $state.raw<typeof import('./screens/SettingsScreen.svelte').default>();
  let StatsScreen = $state.raw<typeof import('./screens/StatsScreen.svelte').default>();
  let PlayerScreen = $state.raw<typeof import('./screens/PlayerScreen.svelte').default>();
  const loadPlayer = () => import('./screens/PlayerScreen.svelte').then((m) => (PlayerScreen = m.default));
  async function loadSettings() {
    const [settings, stats] = await Promise.all([
      import('./screens/SettingsScreen.svelte'),
      import('./screens/StatsScreen.svelte'),
    ]);
    SettingsScreen = settings.default;
    StatsScreen = stats.default;
  }

  // Every level stays mounted under the one shown, so a return finds it as it was left: its data,
  // its open tab, and the element and scroll it held.
  interface Level {
    id: number;
    route: Route;
    focus: Element | null;
    scrollY: number;
  }
  let levels = 0;
  const level = (route: Route): Level => ({ id: levels++, route, focus: null, scrollY: 0 });
  let stack = $state.raw<Level[]>([level({ name: 'home' })]);
  let top = $derived(stack[stack.length - 1]);
  let hasSources = $derived((bootstrap?.sources.length ?? 0) > 0);
  let scanning = $derived(bootstrap?.scan_progress !== null && bootstrap?.scan_progress !== undefined);

  async function refreshBootstrap() {
    try {
      const data = await api.bootstrap();
      bootstrap = data;
      const next = resolveLang(data.language);
      await loadCatalog(next);
      lang = next;
      document.documentElement.lang = lang;
    } catch {
      // Keep running with defaults if bootstrap fails transiently
    }
  }

  // "system" follows the language the browser prefers, as tvOS follows the system's
  const resolveLang = (choice: LangChoice): Lang =>
    choice === 'system' ? (navigator.language.startsWith('fr') ? 'fr' : 'en') : choice;

  async function changeLang(choice: LangChoice) {
    const next = resolveLang(choice);
    await loadCatalog(next);
    lang = next;
    document.documentElement.lang = next;
    try {
      await api.patchPrefs({ language: choice });
      await refreshBootstrap();
    } catch {
      // Ignore
    }
  }

  function leave() {
    top.focus = document.activeElement;
    top.scrollY = window.scrollY;
  }

  async function land() {
    await tick();
    window.scrollTo({ top: top.scrollY, behavior: 'instant' });
    if (top.focus instanceof HTMLElement && top.focus.isConnected) top.focus.focus({ preventScroll: true });
  }

  // the tab pressed last wins over a Settings still loading
  let selecting: TopTab = 'home';
  async function selectTab(tab: TopTab) {
    selecting = tab;
    if (tab === 'settings' && !SettingsScreen) {
      try {
        await loadSettings();
      } catch {
        if (selecting === tab) chunkFailed = true;
        return;
      }
      if (selecting !== tab) return;
    }
    chunkFailed = false;
    activeTab = tab;
    stack = [level({ name: tab })];
    window.scrollTo({ top: 0, behavior: 'instant' });
    // a screen naming where the remote starts (autofocus) takes it from the tab, as a tvOS default focus does
    await tick();
    document.querySelector<HTMLElement>('main [autofocus]')?.focus({ preventScroll: true });
  }

  function pushRoute(route: Route) {
    leave();
    stack = [...stack, level(route)];
    window.scrollTo({ top: 0, behavior: 'instant' });
  }

  function goBack(): boolean {
    if (stack.length > 1) {
      stack = stack.slice(0, -1);
      void land();
      return true;
    }
    // on a tab's own screen back goes up to the bar, on the same tab
    const tab = document.querySelector<HTMLElement>('.bar [aria-current="page"]');
    if (!tab || tab.contains(document.activeElement)) return false;
    tab.focus({ preventScroll: true });
    window.scrollTo({ top: 0, behavior: 'instant' });
    return true;
  }

  function openTitle(titleId: number, surface?: LaunchSurface) {
    pushRoute({ name: 'detail', titleId, surface });
  }

  function openPerson(personId: number | undefined, personName: string) {
    pushRoute({ name: 'person', personId, personName });
  }

  function openRow(title: string, reason: HomeReason) {
    pushRoute({ name: 'row', title, reason });
  }

  // a second press while the first is being answered starts nothing
  let starting = false;
  async function startPlayback(titleId: number, fileId?: number, surface?: LaunchSurface, startMs?: number) {
    if (starting) return;
    starting = true;
    playErrorToast = '';
    if (!playSession) leave();
    try {
      // the player first: a session is started only for a player that can show it
      if (!PlayerScreen) await loadPlayer();
      chunkFailed = false;
      if (surface) void api.recordLaunch(titleId, surface).catch(() => {});
      const res = await api.play({ titleId, fileId });
      playSession = startMs === undefined ? res : { ...res, start_ms: startMs };
    } catch (err) {
      if (PlayerScreen) playErrorToast = err instanceof Error ? err.message : String(err);
      else chunkFailed = true;
    } finally {
      starting = false;
    }
  }

  function closePlayer(stopped: Promise<{ ticket?: number }>) {
    playSession = null;
    void land();
    void stopped
      .then((r) => (r.ticket === undefined ? changes : api.reach(r.ticket)))
      .then((n) => (changes = Math.max(changes, n)), () => {});
  }

  $effect(() => {
    void refreshBootstrap();
    const idle = requestIdleCallback(() => void loadPlayer().catch(() => {}));
    return () => cancelIdleCallback(idle);
  });

  // the app menu's Settings (Cmd+,) comes as #settings: a move to it, or a load on it (asked during
  // the launch, or a reload); a film playing keeps the screen
  function onHashChange() {
    if (location.hash !== '#settings') return;
    history.replaceState(history.state, '', location.pathname + location.search);
    if (playSession === null) void selectTab('settings');
  }
  onHashChange();

  $effect(() => {
    return attachSpatialNavigation({
      onBack: goBack,
      isPlayerOpen: () => playSession !== null,
    });
  });
</script>

<svelte:window onhashchange={onHashChange} />

<div class="app-shell">
  {#if playErrorToast || chunkFailed}
    <div class="toast glass-raised" role="alert">
      <span>{chunkFailed ? translate(lang, 'common.notLoaded') : playErrorToast}</span>
      <button type="button" class="chip" onclick={() => (playErrorToast = '', chunkFailed = false)}>×</button>
    </div>
  {/if}

  <!-- inert under a film: the page it was started from survives, and nothing under it answers the remote -->
  <main class="stage" inert={playSession !== null}>
    <!-- one bar over the tabs' screens: selecting a tab keeps the remote on the same button -->
    <div hidden={stack.length > 1}>
      <TopNav {lang} {activeTab} onSelectTab={selectTab} />
    </div>
    {#each stack as { id, route }, i (id)}
      <div hidden={i !== stack.length - 1} use:levelBack={{ label: translate(lang, 'common.back'), onBack: i > 0 ? goBack : null, shown: i === stack.length - 1 }}>
        {#if route.name === 'home'}
          <HomeScreen
            {lang}
            {hasSources}
            {scanning}
            {changes}
            onOpenTitle={openTitle}
            onOpenRow={openRow}
            onOpenSettings={() => selectTab('settings')}
            onOpenTaste={() => pushRoute({ name: 'taste' })}
            onPlay={(tid, fid) => void startPlayback(tid, fid, { surface: 'surprise' }, 0)}
          />
        {:else if route.name === 'movies' || route.name === 'series'}
          <LibraryScreen {lang} kind={route.name === 'movies' ? 'movie' : 'show'} onOpenTitle={openTitle} />
        {:else if route.name === 'watchlist'}
          <RowScreen
            {lang}
            title={translate(lang, 'nav.watchlist')}
            reason={{ type: 'watchlist' }}
            tab
            onOpenTitle={openTitle}
          />
        {:else if route.name === 'search'}
          <SearchScreen {lang} onOpenTitle={openTitle} />
        {:else if route.name === 'taste'}
          <TasteScreen {lang} onChanges={(n) => (changes = Math.max(changes, n))} />
        {:else if route.name === 'stats' && StatsScreen}
          <StatsScreen {lang} />
        {:else if route.name === 'settings' && SettingsScreen}
          <SettingsScreen
            {lang}
            {bootstrap}
            onChangeLang={changeLang}
            onRefreshBootstrap={refreshBootstrap}
            onOpenStats={() => pushRoute({ name: 'stats' })}
          />
        {:else if route.name === 'detail'}
          <DetailScreen
            {lang}
            {changes}
            titleId={route.titleId}
            originSurface={route.surface}
            onPlay={startPlayback}
            onOpenTitle={openTitle}
            onOpenPerson={openPerson}
          />
        {:else if route.name === 'person'}
          <PersonScreen {lang} personId={route.personId} personName={route.personName} onOpenTitle={openTitle} />
        {:else if route.name === 'row'}
          <RowScreen {lang} title={route.title} reason={route.reason} onOpenTitle={openTitle} />
        {/if}
      </div>
    {/each}
  </main>

  {#if playSession && PlayerScreen}
    <PlayerScreen
      {lang}
      session={playSession}
      jitless={bootstrap?.capabilities.jitless ?? false}
      onPlayNext={(tid, fid) => void startPlayback(tid, fid, { surface: 'queue' })}
      onRetry={(at) => playSession && void startPlayback(playSession.title_id, playSession.file_id, undefined, at)}
      onClose={closePlayer}
    />
  {/if}
</div>

<style>
  .app-shell {
    min-height: 100vh;
    background: var(--bg-0);
    color: var(--text);
  }

  .stage {
    min-height: 100vh;
  }

  .toast {
    position: fixed;
    bottom: 24px;
    right: var(--gutter);
    z-index: 90;
    padding: 12px 16px;
    display: flex;
    align-items: center;
    gap: 12px;
    border-color: rgba(255, 107, 107, 0.45);
    color: var(--error);
    font-size: 14px;
  }
</style>
