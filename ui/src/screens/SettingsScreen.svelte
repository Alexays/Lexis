<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { api } from '../lib/api.ts';
  import { sectionEntry } from '../lib/focus.ts';
  import { formatRelativeTime } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import { playerPrefs, savePlayerPrefs } from '../lib/playerPrefs.svelte.ts';
  import Icon from '../components/Icon.svelte';
  import type {
    BootstrapResponse,
    Lang,
    LangChoice,
    PlexChoice,
    PlexLink,
    SourceInfo,
    SourcesResponse,
    StepAsideReach,
  } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    bootstrap: BootstrapResponse | null;
    onChangeLang: (choice: LangChoice) => void;
    onRefreshBootstrap: () => Promise<void>;
    onOpenStats: () => void;
    /** The library's first source is in: its films land on the home. */
    onFirstSource: () => void;
  }

  let { lang, bootstrap, onChangeLang, onRefreshBootstrap, onOpenStats, onFirstSource }: Props = $props();

  // the system first and chosen until a language is pinned, as tvOS offers them
  let language = $derived<LangChoice>(bootstrap?.prefs.language ?? lang);
  let languageNames = $derived([
    ['system', translate(lang, 'settings.languageSystem')],
    ['fr', 'Français'],
    ['en', 'English'],
  ]);

  // the page itself at null, else what is open over it: 'add', 'advanced', or the id of a source
  let depth = $state<string | null>(untrack(() => (bootstrap?.sources.length === 0 ? 'add' : null)));
  let kind = $state<'plex' | 'jellyfin' | 'local'>('plex');

  let sourcesData = $state<SourcesResponse | null>(null);
  let localPath = $state('');
  let actionError = $state('');
  let armedRemoveId = $state<string | null>(null);
  let busy = $state(false);

  // Plex PIN flow
  let plexLink = $state.raw<PlexLink | null>(null);
  let plexState = $state<'idle' | 'waiting' | 'probing' | 'choices' | 'expired'>('idle');
  let plexChoices = $state<PlexChoice[]>([]);

  // Jellyfin / Emby
  let jfUrl = $state('');
  let jfUsername = $state('');
  let jfPassword = $state('');
  let jfApiKey = $state('');
  let jfError = $state('');
  let jfConnecting = $state(false);

  // TMDB & Recommendations
  let tmdbInput = $state('');
  let tmdbSaved = $state(false);

  async function loadSources() {
    try {
      sourcesData = await api.sources();
    } catch (e) {
      actionError = e instanceof Error ? e.message : String(e);
    }
  }

  async function sourcesChanged() {
    const first = sourcesData?.sources.length === 0;
    await onRefreshBootstrap();
    if (first) return onFirstSource();
    await go(null);
    await loadSources();
  }

  async function addLocal(e: Event) {
    e.preventDefault();
    const root = localPath.trim();
    if (!root) return;
    busy = true;
    actionError = '';
    try {
      await api.addLocalSource(root, true);
      localPath = '';
      await sourcesChanged();
    } catch (err) {
      actionError = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function addJellyfin(e: Event) {
    e.preventDefault();
    const serverUrl = jfUrl.trim();
    const username = jfUsername.trim();
    if (!serverUrl || !username) return;
    jfConnecting = true;
    jfError = '';
    actionError = '';
    try {
      await api.addJellyfinSource({
        serverUrl,
        username,
        password: jfPassword,
        apiKey: jfApiKey.trim(),
      });
      jfUrl = '';
      jfUsername = '';
      jfPassword = '';
      jfApiKey = '';
      await sourcesChanged();
    } catch (err) {
      jfError = err instanceof Error ? err.message : String(err);
    } finally {
      jfConnecting = false;
    }
  }

  async function triggerScan(full = false) {
    busy = true;
    actionError = '';
    try {
      await api.scanSources(full);
      await loadSources();
      await onRefreshBootstrap();
    } catch (err) {
      actionError = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function removeSource(id: string) {
    if (armedRemoveId !== id) {
      armedRemoveId = id;
      return;
    }
    busy = true;
    actionError = '';
    try {
      await api.removeSource(id);
      await sourcesChanged();
    } catch (err) {
      actionError = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function startPlexLink() {
    busy = true;
    actionError = '';
    plexChoices = [];
    try {
      plexLink = await api.plexPin();
      plexState = 'waiting';
    } catch (err) {
      actionError = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function cancelPlexLink() {
    const link = plexLink;
    plexLink = null;
    plexState = 'idle';
    plexChoices = [];
    if (link) void api.plexCancel(link.handle).catch(() => {});
  }

  async function choosePlexServer(choice: PlexChoice) {
    if (!plexLink) return;
    busy = true;
    actionError = '';
    try {
      await api.plexChoose(plexLink.handle, choice.id, choice.name);
      plexLink = null;
      plexState = 'idle';
      plexChoices = [];
      await sourcesChanged();
    } catch (err) {
      actionError = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function saveTmdb(e: Event) {
    e.preventDefault();
    busy = true;
    actionError = '';
    tmdbSaved = false;
    try {
      await api.setTmdbKey(tmdbInput.trim());
      tmdbInput = '';
      tmdbSaved = true;
      await loadSources();
      await onRefreshBootstrap();
    } catch (err) {
      actionError = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function clearTmdb() {
    busy = true;
    actionError = '';
    try {
      await api.setTmdbKey('');
      await loadSources();
      await onRefreshBootstrap();
    } catch (err) {
      actionError = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function triggerEmbeddings(model?: string) {
    busy = true;
    actionError = '';
    try {
      await api.downloadEmbeddings(model);
      await loadSources();
      await onRefreshBootstrap();
    } catch (err) {
      actionError = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function setPref(patch: Parameters<typeof api.patchPrefs>[0]) {
    try {
      await api.patchPrefs(patch);
      await onRefreshBootstrap();
    } catch {
      // Ignore
    }
  }

  let openSource = $derived(sourcesData?.sources.find((s) => s.id === depth));

  function scanState(src: SourceInfo): string {
    return src.last_scan
      ? translate(lang, 'settings.lastScan', { when: formatRelativeTime(src.last_scan, lang) })
      : translate(lang, 'settings.neverScanned');
  }

  let pageEl = $state<HTMLElement>();

  // a level lands the focus on its first control, a return on what opened the level it leaves
  async function go(to: string | null) {
    const from = depth;
    depth = to;
    armedRemoveId = null;
    await tick();
    const controls = [...(pageEl?.querySelectorAll<HTMLElement>(':is(button, input):not(.back, :disabled)') ?? [])];
    window.scrollTo({ top: 0, behavior: 'instant' });
    const opener = controls.find((c) => to === null && c.dataset.opens === from);
    (opener ?? (controls[0] ? sectionEntry(controls[0], document.body) : pageEl?.querySelector<HTMLElement>('.back')))?.focus();
  }

  // Back closes a level before it leaves the screen.
  $effect(() => {
    const back = (e: Event) => {
      if (depth === null) return;
      void go(null);
      e.preventDefault();
    };
    pageEl?.addEventListener('back', back);
    return () => pageEl?.removeEventListener('back', back);
  });

  // Initial load on mount
  $effect(() => {
    void loadSources();
  });

  // Bounded Plex PIN poll ONLY while linking is actively in progress (zero timer at idle)
  $effect(() => {
    if (!plexLink || (plexState !== 'waiting' && plexState !== 'probing')) return;
    const { handle } = plexLink;
    const timer = window.setInterval(async () => {
      try {
        const res = await api.plexPoll(handle);
        if (res.state === 'expired') {
          plexState = 'expired';
          plexLink = null;
        } else if (res.state === 'linked') {
          if (res.choices_ready) {
            plexChoices = res.choices;
            plexState = 'choices';
          } else {
            plexState = 'probing';
          }
        }
      } catch (err) {
        actionError = err instanceof Error ? err.message : String(err);
        plexState = 'idle';
        plexLink = null;
      }
    }, 2000);
    return () => window.clearInterval(timer);
  });

  // While a scan or a pass runs, the sources are read again each time the host settles a step of it,
  // and the app's own copy once it ends
  const running = (s: SourcesResponse) =>
    !!s.scan_progress || (s.pass_run.phase !== 'idle' && s.pass_run.phase !== 'done');
  $effect(() => {
    if (!sourcesData || !running(sourcesData)) return;
    let live = true;
    void api
      .changes(sourcesData.changes)
      .then(async () => {
        if (!live) return;
        await loadSources();
        if (sourcesData && !running(sourcesData)) await onRefreshBootstrap();
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  });
</script>

<!-- a row that opens another page -->
{#snippet door(label: string, caption: string, opens: string | undefined, open: () => void)}
  <button type="button" class="source ringed door" data-opens={opens} onclick={open}>
    <span class="words">
      <span class="name">{label}</span>
      <span class="muted">{caption}</span>
    </span>
    <Icon name="next" />
  </button>
{/snippet}

<!-- one labelled row of a settings card: the picked word stands on a lighter pill -->
{#snippet setting(label: string, caption: string, options: string[][], selected: string | undefined, pick: (value: string) => void)}
  <div class="setting" data-focus-section="current">
    <div class="words">
      <span class="name">{translate(lang, label)}</span>
      <span class="muted">{translate(lang, caption)}</span>
    </div>
    <div class="segmented" role="group" aria-label={translate(lang, label)}>
      {#each options as [value, name] (value)}
        <button type="button" class="chip" class:active={value === selected} aria-current={value === selected || undefined} onclick={() => pick(value)}>
          {name}
        </button>
      {/each}
    </div>
  </div>
{/snippet}

<div class="settings-screen" bind:this={pageEl}>
  {#if depth !== null}
    <div data-focus-section>
      <button type="button" class="back lit" onclick={() => go(null)}>
        <Icon name="back" />
        {translate(lang, 'settings.title')}
      </button>
    </div>
  {/if}
  {#if actionError}
    <div class="error-banner" role="alert">{actionError}</div>
  {/if}

  {#if depth === 'add'}
    <h1 class="t-title">{translate(lang, 'settings.addSource')}</h1>
    <div class="segmented kinds" role="group" aria-label={translate(lang, 'settings.addSourceKind')}>
      {#each ['plex', 'jellyfin', 'local'] as const as k (k)}
        <button type="button" class="chip" class:active={kind === k} aria-current={kind === k || undefined} onclick={() => (kind = k)}>
          {translate(lang, `sourceModule.${k}.label`)}
        </button>
      {/each}
    </div>

    {#if kind === 'local'}
      <form class="setting-card" onsubmit={addLocal}>
        <input
          class="field"
          type="text"
          bind:value={localPath}
          aria-label={translate(lang, 'settings.addLocal')}
          placeholder={translate(lang, 'settings.localPlaceholder')}
        />
        <button type="submit" class="btn btn-primary" disabled={busy || !localPath.trim()}>
          {translate(lang, 'settings.add')}
        </button>
      </form>
    {:else if kind === 'jellyfin'}
      <form class="setting-card" onsubmit={addJellyfin}>
        <p class="muted">{translate(lang, 'settings.jellyfinHint')}</p>
        {#if jfError}
          <p class="err-inline" role="alert">{jfError}</p>
        {/if}
        <input
          class="field"
          type="url"
          bind:value={jfUrl}
          aria-label={translate(lang, 'settings.jellyfinUrl')}
          placeholder={translate(lang, 'settings.jellyfinUrlPlaceholder')}
          autocomplete="url"
        />
        <input
          class="field"
          type="text"
          bind:value={jfUsername}
          aria-label={translate(lang, 'settings.jellyfinUser')}
          placeholder={translate(lang, 'settings.jellyfinUser')}
          autocomplete="username"
        />
        <input
          class="field"
          type="password"
          bind:value={jfPassword}
          aria-label={translate(lang, 'settings.jellyfinPassword')}
          placeholder={translate(lang, 'settings.jellyfinPasswordPlaceholder')}
          autocomplete="current-password"
        />
        <input
          class="field"
          type="password"
          bind:value={jfApiKey}
          aria-label={translate(lang, 'settings.jellyfinApiKey')}
          placeholder={translate(lang, 'settings.jellyfinApiKey')}
          autocomplete="off"
        />
        <button
          type="submit"
          class="btn btn-primary"
          disabled={busy || jfConnecting || !jfUrl.trim() || !jfUsername.trim()}
        >
          {jfConnecting
            ? translate(lang, 'settings.jellyfinConnecting')
            : translate(lang, 'settings.jellyfinConnect')}
        </button>
      </form>
    {:else}
      <div class="setting-card">
        {#if plexState === 'idle' || plexState === 'expired'}
          {#if plexState === 'expired'}<p class="err-inline">{translate(lang, 'settings.plexExpired')}</p>{/if}
          <!-- svelte-ignore a11y_autofocus -->
          <button type="button" class="btn btn-primary" autofocus disabled={busy} onclick={startPlexLink}>
            {translate(lang, 'settings.linkPlex')}
          </button>
        {:else if plexState === 'choices'}
          {#if plexChoices.length === 0}
            <p class="muted">{translate(lang, 'settings.plexNoServers')}</p>
          {:else}
            <p class="muted">{translate(lang, 'settings.plexChoose')}</p>
            {#each plexChoices as choice (choice.id)}
              <button type="button" class="btn" disabled={busy} onclick={() => choosePlexServer(choice)}>
                {choice.name} · {choice.detail} · {translate(lang, choice.nearby ? 'settings.nearby' : 'settings.remote')}
              </button>
            {/each}
          {/if}
        {:else if plexLink}
          {@const { code, page, qr } = plexLink}
          <p class="lead">{translate(lang, 'settings.plexInstruction')}</p>
          <div class="plex-link">
            {#if qr}
              <!-- a reader needs four modules of white around the code -->
              <svg class="qr" viewBox="-4 -4 {qr.size + 8} {qr.size + 8}" aria-hidden="true"><path d={qr.path} /></svg>
            {/if}
            <div class="plex-code t-tabular">{code}</div>
          </div>
          <p class="muted">
            {translate(lang, plexState === 'probing' ? 'settings.plexProbing' : 'settings.plexWaiting')}
          </p>
          <div class="actions">
            {#if bootstrap?.capabilities.browser}
              <button type="button" class="btn btn-primary" onclick={() => void api.openPage(page)}>
                {translate(lang, 'settings.plexOpen')}
              </button>
            {/if}
            <button type="button" class="btn" onclick={cancelPlexLink}>{translate(lang, 'common.cancel')}</button>
          </div>
        {/if}
      </div>
    {/if}
  {:else if openSource}
    <h1 class="t-title">{openSource.name || openSource.id}</h1>
    <p class="muted">{openSource.detail}</p>
    <p class="muted">{translate(lang, 'settings.holds', { titles: openSource.titles, files: openSource.files })}</p>
    <p class="muted">{scanState(openSource)}</p>
    {#if openSource.last_error}
      <p class="err-inline">{openSource.last_error}</p>
    {/if}
    <div class="actions">
      <button type="button" class="btn" disabled={busy || Boolean(sourcesData?.scan_progress)} onclick={() => triggerScan(false)}>
        {translate(lang, sourcesData?.scan_progress ? 'settings.scanning' : 'settings.scanAll')}
      </button>
      <button type="button" class="btn" class:btn-danger={armedRemoveId === openSource.id} onclick={() => openSource && removeSource(openSource.id)}>
        {translate(lang, armedRemoveId === openSource.id ? 'settings.removeArmed' : 'settings.remove')}
      </button>
    </div>
  {:else if depth === 'advanced'}
    <h1 class="t-title">{translate(lang, 'settings.advanced')}</h1>
    <div class="setting-card">
      {@render setting(
        'settings.stepAside',
        'settings.stepAsideCaption',
        (['close', 'default', 'far'] as const).map((r) => [r, translate(lang, `settings.stepAside${r[0].toUpperCase()}${r.slice(1)}`)]),
        bootstrap?.step_aside_reach,
        (r) => setPref({ step_aside_reach: r as StepAsideReach }),
      )}
      <hr />
      {@render setting(
        'settings.passes',
        'settings.passesCaption',
        ['1', '3', '5'].map((p) => [p, p]),
        String(bootstrap?.tonight_passes),
        (p) => setPref({ tonight_passes: Number(p) }),
      )}
      <hr />
      {@render setting(
        'player.figures',
        'settings.figuresCaption',
        [['yes', translate(lang, 'settings.yes')], ['no', translate(lang, 'settings.no')]],
        playerPrefs.figures ? 'yes' : 'no',
        (v) => savePlayerPrefs({ figures: v === 'yes' }),
      )}
    </div>
    <form class="setting-card" onsubmit={saveTmdb}>
      <h2>{translate(lang, 'settings.tmdb')}</h2>
      <p class="muted" class:saved={tmdbSaved} role="status">
        {translate(lang, sourcesData?.has_tmdb_key ? 'settings.tmdbStored' : 'settings.tmdbMissing')}
      </p>
      <input class="field" type="password" bind:value={tmdbInput} aria-label={translate(lang, 'settings.tmdbField')} placeholder={translate(lang, 'settings.tmdbField')} />
      <div class="actions">
        <button type="submit" class="btn" disabled={busy}>{translate(lang, 'settings.saveTmdb')}</button>
        {#if sourcesData?.has_tmdb_key}
          <button type="button" class="btn" disabled={busy} onclick={clearTmdb}>{translate(lang, 'settings.removeTmdb')}</button>
        {/if}
      </div>
      <p class="muted">{translate(lang, 'settings.tmdbHint')} {translate(lang, 'settings.tmdbRemoveHint')}</p>
    </form>
    <div class="setting-card">
      <h2>{translate(lang, 'settings.library')}</h2>
      {#if sourcesData}
        <p class="muted t-tabular">
          {translate(lang, 'settings.embeddingsStatus', {
            total: sourcesData.pass_progress.total,
            embedded: sourcesData.pass_progress.embedded,
          })}
        </p>
      {/if}
      <button type="button" class="btn" disabled={busy} onclick={() => triggerEmbeddings()}>
        {translate(lang, 'settings.embeddingsDownload')}
      </button>
      {#if sourcesData}
        {@const used = sourcesData.encoder || 'small'}
        <hr />
        {@render setting(
          'settings.encoder',
          'settings.encoderCaption',
          ['small', 'base'].map((m) => [m, translate(lang, `settings.encoder.${m}`)]),
          used,
          (m) => void (m !== used && triggerEmbeddings(m)),
        )}
      {/if}
    </div>
    {@render door(translate(lang, 'settings.recoStats'), translate(lang, 'settings.recoStatsSummary'), undefined, onOpenStats)}
    {#if bootstrap?.tmdb_attribution}
      <p class="t-label">{bootstrap.tmdb_attribution}</p>
    {/if}
  {:else}
    {@const sources = sourcesData?.sources ?? []}
    <h1 class="t-title">{translate(lang, 'settings.title')}</h1>

    <section>
      <h2>{translate(lang, 'settings.sources')}</h2>
      {#if sourcesData && sources.length === 0}
        <p class="muted">{translate(lang, 'settings.noSources')}</p>
      {/if}
      {#each sources as src (src.id)}
        <button type="button" class="source ringed" class:failed={src.last_error} data-opens={src.id} onclick={() => go(src.id)}>
          <span class="well"><Icon name={src.module === 'local' ? 'folder' : 'server'} /></span>
          <span class="words">
            <span class="name">{src.name || src.id}</span>
            <span class="muted">{translate(lang, `sourceModule.${src.module}.label`)}</span>
            {#if src.last_error}<span class="err-inline">{src.last_error}</span>{/if}
          </span>
          <span class="words end">
            <span class="state">{scanState(src)}</span>
            {#if src.last_scan}<span class="muted">{translate(lang, 'settings.titlesCount', { n: src.titles.toLocaleString(lang) })}</span>{/if}
          </span>
        </button>
      {/each}
      <div class="actions">
        <button type="button" class="btn" data-opens="add" onclick={() => go('add')}>
          <Icon name="plus" />
          {translate(lang, 'settings.addSource')}
        </button>
        {#if sources.length > 0}
          <button type="button" class="btn" disabled={busy || Boolean(sourcesData?.scan_progress)} onclick={() => triggerScan(false)}>
            {translate(lang, sourcesData?.scan_progress ? 'settings.scanning' : 'settings.scanAll')}
          </button>
        {/if}
      </div>
    </section>

    <div class="setting-card">
      {@render setting(
        'settings.languageInterface',
        'settings.languageCaption',
        languageNames,
        language,
        (l) => onChangeLang(l as LangChoice),
      )}
      <hr />
      {@render setting(
        'settings.dolbyVision',
        'settings.dolbyVisionCaption',
        [['on', 'Dolby Vision'], ['off', 'HDR10']],
        bootstrap?.prefs.dolby_vision === false ? 'off' : 'on',
        (v) => setPref({ dolby_vision: v === 'on' }),
      )}
      <hr />
      {@render setting(
        'settings.hideSpoilers',
        'settings.hideSpoilersCaption',
        [['yes', translate(lang, 'settings.yes')], ['no', translate(lang, 'settings.no')]],
        bootstrap?.prefs?.hide_spoilers === false ? 'no' : 'yes',
        (v) => setPref({ hide_spoilers: v === 'yes' }),
      )}
    </div>

    {@render door(translate(lang, 'settings.advanced'), translate(lang, 'settings.advancedCaption'), 'advanced', () => go('advanced'))}
  {/if}
</div>

<style>
  .settings-screen {
    max-width: calc(70rem + 2 * var(--gutter));
    margin: 0 auto;
    padding: calc(var(--nav-height) + var(--s40)) var(--gutter) var(--s64);
  }

  .settings-screen,
  section,
  .words {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .settings-screen {
    gap: var(--s24);
  }

  section {
    gap: var(--s16);
  }

  h1,
  h2,
  p {
    margin: 0;
  }

  .settings-screen {
    --icon: 1.75rem;
  }

  .back {
    display: flex;
    align-items: center;
    gap: var(--s8);
    margin: -0.5rem 0 -0.5rem -1rem;
    padding: 0.5rem 1.25rem 0.5rem 0.75rem;
    border-radius: var(--radius-pill);
    color: var(--text-secondary);
    font-size: var(--type-caption);
  }

  .muted {
    color: var(--text-muted);
    line-height: 1.35;
    overflow-wrap: anywhere;
  }

  /* the one surface of the page: a group of rows */
  .setting-card,
  .source {
    background: rgb(255 255 255 / 0.05);
    border: 1px solid rgb(255 255 255 / 0.07);
    border-radius: var(--radius-card);
    padding: var(--s24) 1.75rem;
  }

  .setting-card {
    display: flex;
    flex-direction: column;
    gap: var(--s16);
  }

  .setting-card > .btn {
    align-self: flex-start;
    white-space: normal;
  }

  .setting-card hr {
    width: 100%;
    height: 1px;
    margin: var(--s8) 0;
    border: none;
    background: var(--glass-rule);
  }

  .source {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--s8) var(--s24);
    width: 100%;
    font-size: var(--type-caption);
    text-align: left;
  }

  .door {
    grid-template-columns: minmax(0, 1fr) auto;
  }

  .well {
    color: var(--text-secondary);
  }

  .source.failed :is(.well, .state),
  .err-inline {
    color: var(--error);
  }

  .words {
    gap: var(--s8);
  }

  .end {
    align-items: flex-end;
  }

  .name,
  h2 {
    font-size: var(--type-body);
    font-weight: 550;
    letter-spacing: -0.014em;
    color: var(--text);
  }

  .state {
    color: var(--text-secondary);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s16);
  }

  /* one column: the arrows go down a form in its order, left and right staying the text's own */
  .setting-card .field {
    max-width: 44rem;
  }

  .lead {
    margin: 0;
    font-size: var(--type-body);
  }

  .plex-link {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s24) var(--s40);
  }

  .qr {
    width: 22rem;
    border-radius: var(--radius-card);
    background: var(--white);
  }

  .plex-code {
    font-family: var(--font-mono);
    font-size: 7rem;
    line-height: 1.2;
    font-weight: 700;
    letter-spacing: 0.06em;
    color: var(--white);
    user-select: text;
  }

  .saved {
    color: var(--text);
  }

  .error-banner {
    padding: var(--s16) var(--s24);
    border-radius: var(--radius-row);
    background: rgb(255 107 107 / 0.12);
    color: var(--error);
  }

  .setting {
    display: flex;
    align-items: center;
    gap: var(--s40);
  }

  .setting .words {
    flex: 1;
  }

  .segmented {
    flex: none;
    display: flex;
    padding: 0.375rem;
    border-radius: var(--radius-pill);
    background: var(--glass-control);
  }

  .kinds {
    align-self: flex-start;
  }

  .segmented .chip {
    justify-content: center;
    white-space: nowrap;
    color: var(--text-secondary);
  }

  .segmented .chip:not(.active) {
    background: none;
    box-shadow: none;
  }

  .segmented .chip.active {
    color: var(--white);
  }

  @media (max-width: 900px) {
    .back,
    .btn,
    .field,
    .segmented .chip {
      min-height: 4.4rem;
    }
  }

  @media (max-width: 600px) {
    .settings-screen {
      padding-bottom: 10rem;
    }

    .source:not(.door) {
      grid-template-columns: auto minmax(0, 1fr);
    }

    .end {
      grid-column: 2;
      align-items: flex-start;
    }

    .setting {
      flex-direction: column;
      align-items: stretch;
      gap: var(--s16);
    }

    .segmented {
      align-self: stretch;
    }

    .segmented .chip {
      flex: 1 1 auto;
      padding-inline: 1rem;
    }
  }
</style>
