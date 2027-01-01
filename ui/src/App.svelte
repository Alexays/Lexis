<script lang="ts">
  import { api } from './lib/api.ts';
  import { Behind } from './lib/behind.svelte.ts';
  import { loadCatalog, translate } from './lib/i18n.ts';
  import type { Light } from './lib/light.ts';
  import { playerPrefs } from './lib/playerPrefs.svelte.ts';
  import { queue } from './lib/queue.svelte.ts';
  import { sanitizePlayerPrefs } from './lib/prefs.ts';
  import { spoilers } from './lib/spoilers.svelte.ts';
  import { tick } from 'svelte';
  import { attachSpatialNavigation, levelBack, placeOf, returnTo, type Place } from './lib/focus.ts';
  import type {
    BootstrapResponse,
    Channel,
    HomeReason,
    Lang,
    LangChoice,
    LaunchSurface,
    PlayResponse,
    Programme,
    Route,
    TopTab,
  } from './lib/types.ts';
  import Backdrop from './components/Backdrop.svelte';
  import TopNav from './components/TopNav.svelte';
  import DetailScreen from './screens/DetailScreen.svelte';
  import HomeScreen from './screens/HomeScreen.svelte';
  import Icon from './components/Icon.svelte';

  let bootstrap = $state<BootstrapResponse | null>(null);
  let lang = $state<Lang>('en');
  let activeTab = $state<TopTab>('home');
  let playSession = $state<PlayResponse | null>(null);
  // the channel on, which its player zaps from by itself: behind the live screen until it has the whole of it
  let channel = $state.raw<Channel | null>(null);
  let channelFull = $state(false);
  let playErrorToast = $state('');
  // a screen's chunk that did not load (a host updated under the page, a dropped link): said in words,
  // and asked for again on the next press
  let chunkFailed = $state(false);
  // the newest count of host changes a write or a scan answered: screens holding older data read it again
  let changes = $state(0);

  // What the first screen does not draw comes when asked: Settings with its Stats as they open, the
  // others and the player once the first screen is idle, so a press rarely waits for them.
  let SettingsScreen = $state.raw<typeof import('./screens/SettingsScreen.svelte').default>();
  let StatsScreen = $state.raw<typeof import('./screens/StatsScreen.svelte').default>();
  let PlayerScreen = $state.raw<typeof import('./screens/PlayerScreen.svelte').default>();
  let Opening = $state.raw<typeof import('./components/Opening.svelte').default>();
  let TitleActions = $state.raw<typeof import('./components/TitleActions.svelte').default>();
  let LivePlayer = $state.raw<typeof import('./screens/LivePlayer.svelte').default>();
  // how a title's page opens out of its card: a plain fade until it is there
  let moves = $state.raw<typeof import('./lib/opening.ts')>();
  const later = {
    find: () => import('./screens/FindScreen.svelte'),
    person: () => import('./screens/PersonScreen.svelte'),
    row: () => import('./screens/RowScreen.svelte'),
  };
  async function loadPlayer() {
    const [wait, player] = await Promise.all([import('./components/Opening.svelte'), import('./screens/PlayerScreen.svelte')]);
    Opening = wait.default;
    PlayerScreen = player.default;
  }
  const loadActions = () => import('./components/TitleActions.svelte').then((m) => (TitleActions = m.default));
  const loadMoves = () => import('./lib/opening.ts').then((m) => (moves = m));
  const loadLive = () => import('./screens/LiveScreen.svelte');
  const loadLivePlayer = () => import('./screens/LivePlayer.svelte').then((m) => (LivePlayer = m.default));
  async function loadSettings() {
    const [settings, stats] = await Promise.all([
      import('./screens/SettingsScreen.svelte'),
      import('./screens/StatsScreen.svelte'),
    ]);
    SettingsScreen = settings.default;
    StatsScreen = stats.default;
  }

  // Every level stays mounted under the one shown, so a return finds it as it was left: its data,
  // its open tab, and the place and scroll it held.
  interface Level {
    id: number;
    behind: Behind;
    route: Route;
    place: Place | null;
    scrollY: number;
  }
  let levels = 0;
  function level(route: Route): Level {
    const behind = new Behind();
    if (route.name === 'detail') behind.titleId = route.titleId;
    return { id: levels++, route, behind, place: null, scrollY: 0 };
  }
  let stack = $state.raw<Level[]>([level({ name: 'home' })]);
  let top = $derived(stack[stack.length - 1]);
  // the level gone back from, while it fades
  let left = $state.raw<Level | null>(null);
  // the colours of the picture behind the screens, which light the one that shows it
  let light = $state<Light | null>(null);
  let hasSources = $derived((bootstrap?.sources.length ?? 0) > 0);
  let live = $derived(bootstrap?.live ?? false);
  // a film or a channel has the screen, over the stage
  let playing = $derived(playSession !== null || channelFull);
  let scanning = $derived(bootstrap?.scan_progress !== null && bootstrap?.scan_progress !== undefined);

  async function refreshBootstrap() {
    try {
      const data = await api.bootstrap();
      const launch = !bootstrap;
      bootstrap = data;
      spoilers.hide = data.prefs?.hide_spoilers !== false;
      Object.assign(playerPrefs, sanitizePlayerPrefs(data.prefs?.player));
      const next = resolveLang(data.language);
      await loadCatalog(next);
      lang = next;
      document.documentElement.lang = lang;
      changed(data.library);
      // answered once the scan under way ends
      if (data.scan_progress) void catchUp();
      if (data.asked) await openAsked(data.asked);
      // with channels alone, the home has nothing to show
      else if (launch && live && !hasSources && selecting === 'home') await selectTab('live');
    } catch {
      // Keep running with defaults if bootstrap fails transiently
    }
  }

  // a title pressed on the Top Shelf of an Apple TV takes the place of what was on the screen
  async function openAsked({ title_id, play }: { title_id: number; play: boolean }) {
    opened();
    playSession = channel = null;
    channelFull = false;
    await selectTab('home');
    openTitle(title_id);
    if (play) await startPlayback(title_id);
  }
  Object.assign(window, { lexisAsked: refreshBootstrap });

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
    top.place = placeOf(document.activeElement as HTMLElement);
    top.scrollY = window.scrollY;
  }

  // the remote comes to the screen shown from nowhere: not from an item of the one that fades
  const letGo = () => (document.activeElement as HTMLElement | null)?.blur();

  async function land() {
    await tick();
    window.scrollTo({ top: top.scrollY, behavior: 'instant' });
    if (top.place) returnTo(top.place);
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
    letGo();
    stack = [...stack, level(route)];
    window.scrollTo({ top: 0, behavior: 'instant' });
  }

  function goBack(): boolean {
    opened();
    if (stack.length > 1) {
      const { titleId } = top.route as { titleId?: number };
      top.scrollY = window.scrollY;
      left = top;
      letGo();
      stack = stack.slice(0, -1);
      void land().then(() => (titleId ? moves?.closing(titleId, top.behind.titleId) : undefined));
      return true;
    }
    // on a tab's own screen back goes up to the bar, on the same tab
    const tab = document.querySelector<HTMLElement>('.bar [aria-current="page"]');
    if (!tab || tab.contains(document.activeElement)) return false;
    tab.focus({ preventScroll: true });
    // the last screen of the way alone is scrolled through: a long grid would fly by
    if (window.scrollY > innerHeight) window.scrollTo({ top: innerHeight, behavior: 'instant' });
    window.scrollTo({ top: 0, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth' });
    return true;
  }

  // back on the screen is offered to what the page has open first, as the remote's is
  function pressBack() {
    const back = new Event('back', { bubbles: true, cancelable: true });
    document.querySelector('.level:not([hidden]) > *')?.dispatchEvent(back);
    if (!back.defaultPrevented) goBack();
  }

  // A finger slid in from the left edge takes the page with it, and goes back once far enough.
  let slid: { page: HTMLElement; x: number; y: number } | null = null;
  function slideStart(e: PointerEvent) {
    if (!e.isPrimary || e.pointerType === 'mouse') return;
    const page = document.querySelector<HTMLElement>('.level:not([hidden])')!;
    page.style.cssText = 'transition: none; will-change: transform';
    slid = { page, x: e.clientX, y: e.clientY };
    (e.target as Element).setPointerCapture(e.pointerId);
  }

  function slide(e: PointerEvent) {
    if (slid) slid.page.style.transform = `translateX(${Math.max(0, e.clientX - slid.x)}px)`;
  }

  function slideEnd(e: PointerEvent) {
    if (!slid) return;
    const { page, x, y } = slid;
    slid = null;
    const from = top;
    // left, it fades where the finger let it go
    page.style.cssText = page.style.transform && `transform: ${page.style.transform}`;
    if (e.type === 'pointerup' && e.clientX - x > Math.max(60, Math.abs(e.clientY - y))) pressBack();
    if (top === from) page.removeAttribute('style');
  }

  function openTitle(titleId: number, surface?: LaunchSurface) {
    void moves?.opening(titleId, top.behind.titleId);
    pushRoute({ name: 'detail', titleId, surface });
  }

  function openPerson(personName: string) {
    pushRoute({ name: 'person', personName });
  }

  function openRow(title: string, reason: HomeReason) {
    pushRoute({ name: 'row', title, reason });
  }

  // The film being opened: a second press meanwhile starts nothing, and one given up is no longer it.
  let starting = $state.raw<object | null>(null);
  // its wait has lasted, and hidden the page
  let waited = $state(false);
  // the film on came out of such a wait, over a page already dark
  let covered = $state(false);
  let wait = $state<{ close: () => void }>();

  function startPlayback(titleId: number, fileId?: number, surface?: LaunchSurface, startMs?: number) {
    return start(() => {
      if (surface) void api.recordLaunch(titleId, surface).catch(() => {});
      return api.play({ titleId, fileId });
    }, startMs);
  }

  const onTrailer = (titleId: number) => void start(() => api.trailer(titleId));

  function retry({ title_id, file_id }: PlayResponse, at: number | undefined) {
    void start(() => (file_id === null ? api.trailer(title_id) : api.play({ titleId: title_id, fileId: file_id })), at);
  }

  async function start(ask: () => Promise<PlayResponse>, startMs?: number) {
    if (starting) return;
    const own = (starting = {});
    waited = false;
    playErrorToast = '';
    if (!playSession) leave();
    try {
      // the player first: a session is started only for a player that can show it
      if (!PlayerScreen) await loadPlayer();
      if (starting !== own) return;
      chunkFailed = false;
      const res = await ask();
      if (starting !== own) return void api.stop({ sessionId: res.session_id }).then(catchUp, catchUp);
      opened();
      if (!playSession) covered = waited;
      playSession = startMs === undefined ? res : { ...res, start_ms: startMs };
    } catch {
      void catchUp();
      if (starting !== own) return;
      opened();
      if (PlayerScreen) playErrorToast = translate(lang, 'player.failed');
      else chunkFailed = true;
    }
  }

  // answered, or given up
  function opened() {
    wait?.close();
    starting = null;
  }

  async function playChannel(picked: Channel, to?: Programme) {
    if (to) return pushRoute({ name: 'live', aim: { id: picked.id, start: to.start } });
    leave();
    try {
      if (!LivePlayer) await loadLivePlayer();
      chunkFailed = false;
      channel = picked;
      channelFull = true;
    } catch {
      chunkFailed = true;
    }
  }

  // the channel under the remote, going on behind its screen: one that cannot is said nowhere
  let behind: Channel | null = null;
  async function previewChannel(rested: Channel | null) {
    behind = rested;
    if (rested && !LivePlayer) await loadLivePlayer().catch(() => {});
    if (behind === rested && !channelFull) channel = rested;
  }

  function closeChannel(left: Channel | null) {
    // behind its own screen alone
    channel = top.route.name === 'live' ? left : null;
    if (!channelFull) return;
    channelFull = false;
    void land();
  }

  function closePlayer(stopped: Promise<{ ticket?: number }>) {
    playSession = null;
    void land();
    // a stop that failed gave no ticket: what the film wrote before it is past the last count
    void stopped
      .then((r) => api.reach(r.ticket ?? changes + 1))
      .then(changed, () => {});
  }

  function changed(count: number) {
    if (count <= changes) return;
    changes = count;
    queue.read();
  }

  // One request out at a time, and one more for the returns meanwhile.
  let wanted = false;
  let asking = false;
  async function catchUp() {
    wanted = true;
    if (asking) return;
    asking = true;
    while (wanted) {
      wanted = false;
      changed(await api.catchUp().then((r) => r.library, () => 0));
    }
    asking = false;
  }

  function atIdle(loads: (() => Promise<unknown>)[]) {
    const idle = requestIdleCallback(() => {
      for (const load of loads) void load().catch(() => {});
    });
    return () => cancelIdleCallback(idle);
  }

  $effect(() => {
    void refreshBootstrap();
    return atIdle([loadMoves, ...Object.values(later), loadPlayer, loadActions]);
  });
  $effect(() => {
    if (live) return atIdle([loadLive, loadLivePlayer]);
  });

  // the app menu's Settings (Cmd+,) comes as #settings: a move to it, or a load on it (asked during
  // the launch, or a reload); a film or a channel playing keeps the screen
  function onHashChange() {
    if (location.hash !== '#settings') return;
    history.replaceState(history.state, '', location.pathname + location.search);
    if (!playing && !starting) void selectTab('settings');
  }
  onHashChange();

  $effect(() => {
    return attachSpatialNavigation({
      onBack: goBack,
      isPlayerOpen: () => playing,
      onPlay: (id) => void startPlayback(id),
    });
  });
</script>

<svelte:window
  onfocus={catchUp}
  onhashchange={onHashChange}
  onfocusin={(e) => document.documentElement.classList.toggle('remote', (e.target as Element).matches(':focus-visible'))}
  onpointerdown={() => document.documentElement.classList.remove('remote')}
/>

{#snippet notLoaded()}
  <p class="t-label">{translate(lang, 'common.notLoaded')}</p>
{/snippet}

<!-- for a finger or a pointer: a remote has its own Back, and never lands here -->
{#snippet back(act: () => void)}
  <button type="button" class="back round glass-raised" tabindex="-1" aria-label={translate(lang, 'common.back')} onclick={act}>
    <Icon name="back" />
  </button>
{/snippet}

<div class="app-shell">
  {#if playErrorToast || chunkFailed}
    <div class="toast glass-raised" role="alert" onanimationend={(e) => e.animationName.endsWith('leave') && (playErrorToast = '', chunkFailed = false)}>
      <span>{chunkFailed ? translate(lang, 'common.notLoaded') : playErrorToast}</span>
      <button type="button" class="chip" onclick={() => (playErrorToast = '', chunkFailed = false)}>×</button>
    </div>
  {/if}

  <main class="stage" class:covered={covered && playSession !== null} hidden={playing} style:--ink={light?.ink} style:--light={light?.glow}>
    <Backdrop behind={top.behind} bind:light />
    <!-- one bar over the tabs' screens: selecting a tab keeps the remote on the same button -->
    <div class="tabs" hidden={stack.length > 1} inert={stack.length > 1}>
      <TopNav {lang} {live} {activeTab} onSelectTab={selectTab} />
    </div>
    {#if stack.length > 1}
      <!-- what scrolls under the button goes dark first -->
      <div class="edge"></div>
      {@render back(pressBack)}
      <div class="slide" role="none" onpointerdown={slideStart} onpointermove={slide} onpointerup={slideEnd} onpointercancel={slideEnd}></div>
    {/if}
    {#each left ? [...stack, left] : stack as { id, route, behind, scrollY }, i (id)}
      {@const shown = i === stack.length - 1}
      <!-- the one left stays on the screen where it was scrolled to, for the time it fades -->
      <div
        class="level"
        hidden={!shown}
        inert={!shown}
        style:top={shown ? null : `${top.scrollY - scrollY}px`}
        ontransitionend={(e) => (e.target as Element).parentElement === e.currentTarget && !shown && (left = null)}
        use:levelBack={{ label: translate(lang, 'common.back'), onBack: i > 0 ? goBack : null, shown }}
      >
        {#if route.name === 'home'}
          <HomeScreen
            {lang}
            {hasSources}
            {scanning}
            {changes}
            onOpenTitle={openTitle}
            onOpenRow={openRow}
            onOpenSettings={() => selectTab('settings')}
            {behind}
          />
        {:else if route.name === 'live'}
          {#await loadLive() then { default: LiveScreen }}
            <LiveScreen {lang} onPlay={playChannel} playing={channelFull} behind={channel} start={route.aim} onPreview={previewChannel} />
          {:catch}{@render notLoaded()}{/await}
        {:else if route.name === 'find'}
          {#await later.find() then { default: FindScreen }}
            <FindScreen {lang} {changes} searchBar={bootstrap?.capabilities.search_bar} onOpenTitle={openTitle} onPlayChannel={live ? playChannel : undefined} />
          {:catch}{@render notLoaded()}{/await}
        {:else if route.name === 'stats' && StatsScreen}
          <StatsScreen {lang} />
        {:else if route.name === 'settings' && SettingsScreen}
          <SettingsScreen
            {lang}
            {bootstrap}
            onChangeLang={changeLang}
            onRefreshBootstrap={refreshBootstrap}
            onOpenStats={() => pushRoute({ name: 'stats' })}
            onSelectTab={selectTab}
          />
        {:else if route.name === 'detail'}
          <DetailScreen
            {lang}
            {changes}
            onChanged={changed}
            titleId={route.titleId}
            originSurface={route.surface}
            onPlay={startPlayback}
            onOpenTitle={openTitle}
            onOpenPerson={openPerson}
            {onTrailer}
            arrives={moves?.arrives}
            {behind}
          />
        {:else if route.name === 'person'}
          {#await later.person() then { default: PersonScreen }}
            <PersonScreen {lang} personName={route.personName} onOpenTitle={openTitle} />
          {:catch}{@render notLoaded()}{/await}
        {:else if route.name === 'row'}
          {#await later.row() then { default: RowScreen }}
            <RowScreen {lang} {changes} title={route.title} reason={route.reason} onOpenTitle={openTitle} />
          {:catch}{@render notLoaded()}{/await}
        {/if}
      </div>
    {/each}
  </main>

  {#if TitleActions}
    <TitleActions {lang} onOpenTitle={openTitle} onPlay={startPlayback} onChanged={changed} />
  {/if}

  <!-- before the player, whose ring goes on from this one -->
  {#if starting && Opening}
    <Opening {lang} {back} bind:this={wait} bind:shown={waited} onGiveUp={opened} />
  {/if}

  {#if playSession && PlayerScreen}
    <PlayerScreen
      {lang}
      session={playSession}
      jitless={bootstrap?.capabilities.jitless ?? false}
      onPlayNext={(tid, fid) => void startPlayback(tid, fid, { surface: 'queue' })}
      onRetry={(at) => playSession && retry(playSession, at)}
      onStopped={catchUp}
      onClose={closePlayer}
    />
  {/if}

  {#if channel && LivePlayer}
    <LivePlayer {lang} {channel} full={channelFull} onClose={closeChannel} />
  {/if}
</div>

<style>
  .app-shell {
    min-height: 100vh;
  }

  .stage {
    position: relative;
    min-height: 100vh;
    /* stays under the player while that one fades in */
    transition: display var(--dur-overlay-out) allow-discrete;
  }

  /* a wait has hidden it already, and its ring goes on in the player */
  .covered {
    transition: none;
  }

  .covered ~ :global(.player-root) {
    animation: none;
  }

  .level {
    position: relative;
    transition: transform var(--dur-overlay-out) var(--ease-calm);
  }

  .level[hidden] {
    position: absolute;
    left: 0;
    right: 0;
  }

  /* what is in it fades, and not itself: the engine plays an opacity that moves alone off the page's thread */
  .level[hidden],
  .tabs[hidden] {
    transition: display 180ms allow-discrete;
  }

  .level[hidden] > :global(*),
  .tabs[hidden] > :global(*) {
    opacity: 0;
    will-change: opacity;
    animation: none;
    transition: opacity 180ms ease-out;
  }

  .tabs > :global(*) {
    animation: appear var(--dur-overlay-out) ease-out;
  }

  /* a card's picture on its way to the whole screen, or back (lib/opening.ts) */
  .stage > :global(.shot) {
    position: fixed;
    pointer-events: none;
  }

  .stage > :global(.shot),
  :global(.shot > .dark) {
    inset: 0;
  }

  :global(.shot > .dark) {
    background: rgb(0 0 0 / 0.72);
  }

  /* the screen of the card stays under it, whole, and what is behind changes once covered, at once */
  .stage:global(:not([data-flies='back'])[data-flies]) .level[hidden] {
    transition-duration: 640ms;
  }

  .stage:global(:not([data-flies='back'])[data-flies]) .level[hidden] > :global(*) {
    opacity: 1;
  }

  .stage:global([data-flies='back']) .level:not([hidden]) > :global(* > *) {
    animation: none;
  }

  .stage:global([data-flies]) > :global(.backdrop),
  .stage:global([data-flies]) > :global(.backdrop *) {
    transition-property: none;
  }

  .stage:global([data-flies='bare']) > :global(.backdrop),
  .stage:global([data-flies='over']) > :global(.backdrop > .picture:nth-last-child(2):not(:first-child)) {
    opacity: 0;
  }

  .stage:global([data-flies='soft']) > :global(.backdrop canvas) {
    opacity: 1;
  }

  :global(.shot *) {
    transform-origin: 0 0;
    will-change: transform, opacity;
  }

  :global(.shot :is(div, img)) {
    position: absolute;
    left: 0;
    top: 0;
    width: 100%;
    height: 100%;
    overflow: hidden;
  }

  :global(.shot img) {
    max-width: none;
    object-fit: cover;
    object-position: center 22%;
  }

  /* in the gutter, over no control: the engine leaves it the finger */
  .slide {
    display: none;
    position: fixed;
    inset: 0 auto 0 0;
    z-index: 45;
    width: 16px;
    touch-action: none;
  }

  @media (any-pointer: coarse) {
    .slide {
      display: block;
    }
  }

  .edge {
    display: none;
    position: fixed;
    inset: 0 0 auto;
    z-index: 44;
    height: calc(var(--pill-top) + 7rem);
    background: linear-gradient(rgb(var(--ink) / 0.96), rgb(var(--ink) / 0.86) 60%, transparent);
    /* a page too short to scroll has no timeline, and nothing to darken */
    opacity: 0;
    pointer-events: none;
    animation: darken linear both;
    animation-timeline: scroll(root);
    animation-range: 0 8rem;
  }

  @keyframes leave {
    to {
      opacity: 0;
    }
  }

  @keyframes darken {
    to {
      opacity: 1;
    }
  }

  .back {
    display: none;
    position: fixed;
    top: var(--pill-top);
    left: var(--gutter);
    z-index: 45;
    width: 4.5rem;
    height: 4.5rem;
    place-items: center;
    border-radius: 50%;
    color: var(--white);
  }

  .back {
    --icon: 1.875rem;
  }

  .toast {
    position: fixed;
    top: var(--overscan);
    right: var(--gutter);
    /* over the player */
    z-index: 110;
    /* it goes by itself, once read */
    animation: leave var(--dur-overlay-out) 8s forwards, appear var(--dur-overlay-out) ease-out;
    max-width: calc(100% - 2 * var(--gutter));
    padding: 1rem 1rem 1rem 1.75rem;
    display: flex;
    align-items: center;
    gap: 1.25rem;
    font-size: var(--type-caption);
  }

  @media (any-pointer: fine), (any-pointer: coarse) {
    .edge {
      display: block;
    }

    .back {
      display: grid;
    }

    /* beside the Back */
    .toast {
      max-width: calc(100% - 2 * var(--gutter) - 5.75rem);
    }
  }
</style>
