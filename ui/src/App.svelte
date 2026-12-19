<script lang="ts">
  import { api } from './lib/api.ts';
  import { translate } from './lib/i18n.ts';
  import { attachSpatialNavigation, forgetFocus, rememberFocus, restoreFocus } from './lib/focus.ts';
  import type {
    BootstrapResponse,
    HomeReason,
    Lang,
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
  import PlayerScreen from './screens/PlayerScreen.svelte';
  import RowScreen from './screens/RowScreen.svelte';
  import SearchScreen from './screens/SearchScreen.svelte';
  import SettingsScreen from './screens/SettingsScreen.svelte';
  import StatsScreen from './screens/StatsScreen.svelte';
  import TasteScreen from './screens/TasteScreen.svelte';
  import TonightScreen from './screens/TonightScreen.svelte';

  let bootstrap = $state<BootstrapResponse | null>(null);
  let lang = $state<Lang>('en');
  let activeTab = $state<TopTab>('home');
  let stack = $state<Route[]>([{ name: 'home' }]);
  let playSession = $state<PlayResponse | null>(null);
  let playErrorToast = $state('');

  function routeScope(route: Route): string {
    switch (route.name) {
      case 'detail':
        return `detail:${route.titleId}`;
      case 'person':
        return `person:${route.personId ?? route.personName}`;
      case 'row':
        return `row:${route.title}`;
      default:
        return route.name;
    }
  }

  let currentRoute = $derived(stack[stack.length - 1] ?? { name: 'home' as const });
  let canBack = $derived(stack.length > 1);
  let hasSources = $derived((bootstrap?.sources.length ?? 0) > 0);
  let scanning = $derived(bootstrap?.scan_progress !== null && bootstrap?.scan_progress !== undefined);

  async function refreshBootstrap() {
    try {
      const data = await api.bootstrap();
      bootstrap = data;
      lang = data.language === 'fr' ? 'fr' : 'en';
      document.documentElement.lang = lang;
    } catch {
      // Keep running with defaults if bootstrap fails transiently
    }
  }

  async function changeLang(next: Lang) {
    lang = next;
    document.documentElement.lang = next;
    try {
      await api.patchPrefs({ language: next });
      await refreshBootstrap();
    } catch {
      // Ignore
    }
  }

  function selectTab(tab: TopTab) {
    forgetFocus(tab);
    activeTab = tab;
    stack = [{ name: tab }];
    window.scrollTo({ top: 0, behavior: 'instant' });
  }

  function pushRoute(route: Route) {
    rememberFocus(routeScope(currentRoute));
    stack = [...stack, route];
    window.scrollTo({ top: 0, behavior: 'instant' });
  }

  function goBack(): boolean {
    if (stack.length > 1) {
      stack = stack.slice(0, -1);
      // Screens that render synchronously restore here; Home and Library after their fetch.
      const scope = routeScope(currentRoute);
      requestAnimationFrame(() => restoreFocus(scope));
      return true;
    }
    if (activeTab !== 'home') {
      selectTab('home');
      return true;
    }
    return false;
  }

  function openTitle(titleId: number, surface?: LaunchSurface) {
    pushRoute({ name: 'detail', titleId, surface });
  }

  function openPerson(personId: number | undefined, personName: string) {
    pushRoute({ name: 'person', personId, personName });
  }

  function openRow(title: string, subtitle: string | undefined, reason: HomeReason) {
    pushRoute({ name: 'row', title, subtitle, reason });
  }

  async function startPlayback(titleId: number, fileId?: number, surface?: LaunchSurface) {
    playErrorToast = '';
    if (!playSession) {
      rememberFocus('player');
    }
    if (surface) {
      void api.recordLaunch(titleId, surface).catch(() => {});
    }
    try {
      const res = await api.play({ titleId, fileId });
      playSession = res;
    } catch (err) {
      playErrorToast = err instanceof Error ? err.message : String(err);
    }
  }

  function closePlayer() {
    playSession = null;
    requestAnimationFrame(() => restoreFocus('player'));
  }

  $effect(() => {
    void refreshBootstrap();
  });

  $effect(() => {
    return attachSpatialNavigation({
      onBack: goBack,
      isPlayerOpen: () => playSession !== null,
    });
  });
</script>

<div class="app-shell">
  {#if !playSession && !canBack}
    <TopNav {lang} {activeTab} onSelectTab={selectTab} />
  {/if}

  {#if playErrorToast}
    <div class="toast glass-raised" role="alert">
      <span>{playErrorToast}</span>
      <button type="button" class="chip" onclick={() => (playErrorToast = '')}>×</button>
    </div>
  {/if}

  <main class="stage">
    {#if currentRoute.name === 'home'}
      <HomeScreen
        {lang}
        {hasSources}
        {scanning}
        onOpenTitle={openTitle}
        onPlay={startPlayback}
        onOpenRow={openRow}
        onOpenSettings={() => selectTab('settings')}
      />
    {:else if currentRoute.name === 'tonight'}
      <TonightScreen {lang} onOpenTitle={openTitle} onPlay={startPlayback} />
    {:else if currentRoute.name === 'movies' || currentRoute.name === 'series'}
      {#key currentRoute.name}
        <LibraryScreen
          {lang}
          kind={currentRoute.name === 'movies' ? 'movie' : 'show'}
          onOpenTitle={openTitle}
        />
      {/key}
    {:else if currentRoute.name === 'watchlist'}
      <RowScreen
        {lang}
        title={translate(lang, 'nav.watchlist')}
        reason={{ type: 'watchlist' }}
        onOpenTitle={openTitle}
      />
    {:else if currentRoute.name === 'search'}
      <SearchScreen {lang} onOpenTitle={openTitle} />
    {:else if currentRoute.name === 'taste'}
      <TasteScreen {lang} onOpenTitle={(id) => openTitle(id)} />
    {:else if currentRoute.name === 'stats'}
      <StatsScreen {lang} />
    {:else if currentRoute.name === 'settings'}
      <SettingsScreen
        {lang}
        {bootstrap}
        onChangeLang={changeLang}
        onRefreshBootstrap={refreshBootstrap}
        onOpenStats={() => pushRoute({ name: 'stats' })}
      />
    {:else if currentRoute.name === 'detail'}
      <DetailScreen
        {lang}
        titleId={currentRoute.titleId}
        originSurface={currentRoute.surface}
        onPlay={startPlayback}
        onOpenTitle={openTitle}
        onOpenPerson={openPerson}
      />
    {:else if currentRoute.name === 'person'}
      <PersonScreen
        {lang}
        personId={currentRoute.personId}
        personName={currentRoute.personName}
        onOpenTitle={openTitle}
      />
    {:else if currentRoute.name === 'row'}
      <RowScreen
        {lang}
        title={currentRoute.title}
        subtitle={currentRoute.subtitle}
        reason={currentRoute.reason}
        onOpenTitle={openTitle}
      />
    {/if}
  </main>

  {#if playSession}
    <PlayerScreen
      {lang}
      session={playSession}
      jitless={bootstrap?.capabilities.jitless ?? false}
      onPlayNext={(tid, fid) => void startPlayback(tid, fid, { surface: 'queue' })}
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
