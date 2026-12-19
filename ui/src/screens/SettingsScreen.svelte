<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatRelativeTime } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    BootstrapResponse,
    Lang,
    PlexChoice,
    SourcesResponse,
    StepAsideReach,
  } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    bootstrap: BootstrapResponse | null;
    onChangeLang: (lang: Lang) => void;
    onRefreshBootstrap: () => Promise<void>;
    onOpenStats: () => void;
  }

  let { lang, bootstrap, onChangeLang, onRefreshBootstrap, onOpenStats }: Props = $props();

  type Pane = 'sources' | 'recommendations' | 'language' | 'diagnostics';
  let pane = $state<Pane>('sources');

  let sourcesData = $state<SourcesResponse | null>(null);
  let localPath = $state('');
  let actionError = $state('');
  let armedRemoveId = $state<string | null>(null);
  let busy = $state(false);

  // Plex PIN flow
  let plexCode = $state('');
  let plexHandle = $state('');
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

  async function addLocal(e: Event) {
    e.preventDefault();
    const root = localPath.trim();
    if (!root) return;
    busy = true;
    actionError = '';
    try {
      await api.addLocalSource(root, true);
      localPath = '';
      await loadSources();
      await onRefreshBootstrap();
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
      await loadSources();
      await onRefreshBootstrap();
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
      await api.scanSources(full, false);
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
      armedRemoveId = null;
      await loadSources();
      await onRefreshBootstrap();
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
      const link = await api.plexPin();
      plexCode = link.code;
      plexHandle = link.handle;
      plexState = 'waiting';
    } catch (err) {
      actionError = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function cancelPlexLink() {
    const h = plexHandle;
    plexHandle = '';
    plexCode = '';
    plexState = 'idle';
    plexChoices = [];
    if (h) {
      void api.plexCancel(h).catch(() => {});
    }
  }

  async function choosePlexServer(choice: PlexChoice) {
    if (!plexHandle) return;
    busy = true;
    actionError = '';
    try {
      await api.plexChoose(plexHandle, choice.id, choice.name);
      plexHandle = '';
      plexCode = '';
      plexState = 'idle';
      plexChoices = [];
      await loadSources();
      await onRefreshBootstrap();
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

  async function setReach(reach: StepAsideReach) {
    try {
      await api.patchPrefs({ step_aside_reach: reach });
      await onRefreshBootstrap();
    } catch {
      // Ignore
    }
  }

  async function setPasses(passes: number) {
    try {
      await api.patchPrefs({ tonight_passes: passes });
      await onRefreshBootstrap();
    } catch {
      // Ignore
    }
  }

  // Initial load on mount
  $effect(() => {
    void loadSources();
  });

  // Bounded Plex PIN poll ONLY while linking is actively in progress (zero timer at idle)
  $effect(() => {
    if (!plexHandle || (plexState !== 'waiting' && plexState !== 'probing')) return;
    const handle = plexHandle;
    const timer = window.setInterval(async () => {
      try {
        const res = await api.plexPoll(handle);
        if (res.state === 'expired') {
          plexState = 'expired';
          plexHandle = '';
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
        plexHandle = '';
      }
    }, 2000);
    return () => window.clearInterval(timer);
  });

  // Bounded scan/pass status refresh ONLY while a scan or embedding pass is actively running
  $effect(() => {
    const scanning = sourcesData?.scan_progress !== null && sourcesData?.scan_progress !== undefined;
    const phase = sourcesData?.pass_run.phase ?? 'idle';
    const passActive = phase !== 'idle' && phase !== 'done';
    if (!scanning && !passActive) return;

    const timer = window.setInterval(async () => {
      await loadSources();
      await onRefreshBootstrap();
    }, 1500);
    return () => window.clearInterval(timer);
  });

  // Codec capability probe via native HTMLVideoElement.canPlayType
  let codecProbes = $derived.by(() => {
    if (typeof document === 'undefined') return [];
    const v = document.createElement('video');
    const tests: { label: string; mime: string }[] = [
      { label: 'H.264 / AVC (MP4)', mime: 'video/mp4; codecs="avc1.640028, mp4a.40.2"' },
      { label: 'HEVC / H.265 (MP4)', mime: 'video/mp4; codecs="hvc1.1.6.L120.90"' },
      { label: 'HEVC 10-bit / HDR', mime: 'video/mp4; codecs="hev1.2.4.L150.B0"' },
      { label: 'AV1 (MP4)', mime: 'video/mp4; codecs="av01.0.08M.08"' },
      { label: 'VP9 (WebM)', mime: 'video/webm; codecs="vp9, opus"' },
      { label: 'Dolby Digital (AC-3)', mime: 'video/mp4; codecs="ac-3"' },
      { label: 'Dolby Digital Plus (E-AC-3)', mime: 'video/mp4; codecs="ec-3"' },
    ];
    return tests.map((t) => ({
      label: t.label,
      result: v.canPlayType(t.mime) || 'no',
    }));
  });
</script>

<div class="settings-screen">
  <aside class="sidebar">
    <h1 class="t-title">{translate(lang, 'settings.title')}</h1>
    <nav class="pane-nav" aria-label="Settings sections">
      {#each (['sources', 'recommendations', 'language', 'diagnostics'] as const) as p (p)}
        <button
          type="button"
          class="pane-btn"
          class:active={pane === p}
          onclick={() => (pane = p)}
        >
          {translate(lang, `settings.${p}`)}
        </button>
      {/each}
      <button type="button" class="pane-btn proposals" onclick={onOpenStats}>
        {translate(lang, 'settings.recoStats')}
      </button>
    </nav>
  </aside>

  <section class="pane-content">
    {#if actionError}
      <div class="error-banner" role="alert">{actionError}</div>
    {/if}

    {#if pane === 'sources'}
      <div class="panel glass-panel">
        <div class="panel-head">
          <h2 class="t-headline">{translate(lang, 'settings.sources')}</h2>
          <button
            type="button"
            class="btn btn-sm btn-primary"
            disabled={busy || Boolean(sourcesData?.scan_progress)}
            onclick={() => triggerScan(false)}
          >
            {sourcesData?.scan_progress
              ? translate(lang, 'settings.scanning')
              : translate(lang, 'settings.scanAll')}
          </button>
        </div>

        {#if sourcesData?.scan_progress}
          <p class="status-line t-tabular">
            {sourcesData.scan_progress.sources_done} / {sourcesData.scan_progress.sources_total} · {sourcesData.scan_progress.current_source}
          </p>
        {/if}

        {#if !sourcesData || sourcesData.sources.length === 0}
          <p class="muted">{translate(lang, 'settings.noSources')}</p>
        {:else}
          <div class="source-list">
            {#each sourcesData.sources as src (src.id)}
              <div class="source-row">
                <div class="source-meta">
                  <strong>{src.name || src.id}</strong>
                  <span class="detail">{src.detail}</span>
                  <span class="sub t-tabular">
                    {translate(lang, 'settings.holds', { titles: src.titles, files: src.files })}
                    ·
                    {src.last_scan
                      ? translate(lang, 'settings.lastScan', { when: formatRelativeTime(src.last_scan, lang) })
                      : translate(lang, 'settings.neverScanned')}
                  </span>
                  {#if src.last_error}
                    <span class="err-inline">{src.last_error}</span>
                  {/if}
                </div>
                <button
                  type="button"
                  class="btn btn-sm"
                  class:btn-danger={armedRemoveId === src.id}
                  onclick={() => removeSource(src.id)}
                >
                  {armedRemoveId === src.id
                    ? translate(lang, 'settings.removeArmed')
                    : translate(lang, 'settings.remove')}
                </button>
              </div>
            {/each}
          </div>
        {/if}
      </div>

      <!-- Add local folder -->
      <div class="panel glass-panel">
        <h3 class="t-row-title">{translate(lang, 'settings.addLocal')}</h3>
        <form class="inline-form" onsubmit={addLocal}>
          <input
            class="field"
            type="text"
            bind:value={localPath}
            placeholder={translate(lang, 'settings.localPlaceholder')}
          />
          <button type="submit" class="btn btn-primary" disabled={busy || !localPath.trim()}>
            {translate(lang, 'settings.add')}
          </button>
        </form>
      </div>

      <!-- Add Jellyfin / Emby server -->
      <div class="panel glass-panel">
        <h3 class="t-row-title">{translate(lang, 'settings.addJellyfin')}</h3>
        <p class="muted">{translate(lang, 'settings.jellyfinHint')}</p>
        {#if jfError}
          <p class="err-inline" role="alert">{jfError}</p>
        {/if}
        <form class="jf-form" onsubmit={addJellyfin}>
          <input
            class="field"
            type="url"
            bind:value={jfUrl}
            aria-label={translate(lang, 'settings.jellyfinUrl')}
            placeholder={translate(lang, 'settings.jellyfinUrlPlaceholder')}
            autocomplete="url"
          />
          <div class="jf-creds">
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
          </div>
        </form>
      </div>

      <!-- Link Plex account via PIN flow -->
      <div class="panel glass-panel">
        <div class="panel-head">
          <h3 class="t-row-title">{translate(lang, 'settings.linkPlex')}</h3>
          {#if plexState === 'idle' || plexState === 'expired'}
            <button type="button" class="btn btn-sm" disabled={busy} onclick={startPlexLink}>
              {translate(lang, 'settings.linkPlex')}
            </button>
          {:else}
            <button type="button" class="btn btn-sm" onclick={cancelPlexLink}>
              {translate(lang, 'common.cancel')}
            </button>
          {/if}
        </div>

        {#if plexState === 'waiting' || plexState === 'probing'}
          <div class="plex-box">
            <p class="muted">{translate(lang, 'settings.plexInstruction')}</p>
            <div class="plex-code t-tabular">{plexCode}</div>
            <p class="t-label">
              {translate(
                lang,
                plexState === 'probing' ? 'settings.plexProbing' : 'settings.plexWaiting',
              )}
            </p>
          </div>
        {:else if plexState === 'expired'}
          <p class="err-inline">{translate(lang, 'settings.plexExpired')}</p>
        {:else if plexState === 'choices'}
          {#if plexChoices.length === 0}
            <p class="muted">{translate(lang, 'settings.plexNoServers')}</p>
          {:else}
            <p class="t-label">{translate(lang, 'settings.plexChoose')}</p>
            <div class="source-list">
              {#each plexChoices as choice (choice.id)}
                <div class="source-row">
                  <div class="source-meta">
                    <strong>{choice.name}</strong>
                    <span class="detail">
                      {choice.detail} · {translate(lang, choice.nearby ? 'settings.nearby' : 'settings.remote')}
                    </span>
                  </div>
                  <button
                    type="button"
                    class="btn btn-sm btn-primary"
                    disabled={busy}
                    onclick={() => choosePlexServer(choice)}
                  >
                    {translate(lang, 'settings.add')}
                  </button>
                </div>
              {/each}
            </div>
          {/if}
        {/if}
      </div>
    {:else if pane === 'recommendations'}
      <!-- TMDB API key -->
      <div class="panel glass-panel">
        <div class="panel-head">
          <h2 class="t-headline">{translate(lang, 'settings.tmdb')}</h2>
          <span class="t-label">
            {sourcesData?.has_tmdb_key
              ? translate(lang, 'settings.tmdbStored')
              : translate(lang, 'settings.tmdbMissing')}
          </span>
        </div>
        <p class="muted">{translate(lang, 'settings.tmdbHint')}</p>
        <form class="inline-form" onsubmit={saveTmdb}>
          <input
            class="field"
            type="password"
            bind:value={tmdbInput}
            placeholder={translate(lang, 'settings.tmdbField')}
          />
          <button type="submit" class="btn btn-primary" disabled={busy || !tmdbInput.trim()}>
            {translate(lang, 'settings.saveTmdb')}
          </button>
          {#if sourcesData?.has_tmdb_key}
            <button type="button" class="btn btn-danger" disabled={busy} onclick={clearTmdb}>
              {translate(lang, 'settings.removeTmdb')}
            </button>
          {/if}
        </form>
        {#if tmdbSaved}
          <p class="ok-inline">{translate(lang, 'settings.tmdbStored')}</p>
        {/if}
      </div>

      <!-- On-device embeddings -->
      <div class="panel glass-panel">
        <h2 class="t-headline">{translate(lang, 'settings.embeddings')}</h2>
        {#if sourcesData}
          <p class="muted t-tabular">
            {translate(lang, 'settings.embeddingsStatus', {
              described: sourcesData.pass_progress.described,
              total: sourcesData.pass_progress.total,
              linked: sourcesData.pass_progress.linked,
              embedded: sourcesData.pass_progress.embedded,
              phase: sourcesData.pass_run.phase,
            })}
          </p>
          <div class="chip-row">
            <span class="t-label">{translate(lang, 'settings.encoder')}:</span>
            <span class="mono">{sourcesData.encoder || 'small'}</span>
          </div>
        {/if}
        <div class="chip-row">
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={busy}
            onclick={() => triggerEmbeddings()}
          >
            {translate(lang, 'settings.embeddingsDownload')}
          </button>
        </div>
      </div>

      <!-- Step-aside reach & tonight passes -->
      <div class="panel glass-panel">
        <h3 class="t-row-title">{translate(lang, 'settings.stepAside')}</h3>
        <div class="chip-row">
          {#each (['close', 'default', 'far'] as const) as r (r)}
            <button
              type="button"
              class="chip"
              class:active={bootstrap?.step_aside_reach === r}
              onclick={() => setReach(r)}
            >
              {translate(
                lang,
                r === 'close'
                  ? 'settings.stepAsideClose'
                  : r === 'far'
                    ? 'settings.stepAsideFar'
                    : 'settings.stepAsideDefault',
              )}
            </button>
          {/each}
        </div>

        <h3 class="t-row-title space-top">{translate(lang, 'settings.passes')}</h3>
        <div class="chip-row">
          {#each [1, 3, 5] as p (p)}
            <button
              type="button"
              class="chip t-tabular"
              class:active={bootstrap?.tonight_passes === p}
              onclick={() => setPasses(p)}
            >
              {p}
            </button>
          {/each}
        </div>
      </div>
    {:else if pane === 'language'}
      <div class="panel glass-panel">
        <h2 class="t-headline">{translate(lang, 'settings.languageInterface')}</h2>
        <p class="muted">{translate(lang, 'settings.languageCaption')}</p>
        <div class="chip-row">
          <button
            type="button"
            class="btn"
            class:btn-accent={lang === 'en'}
            onclick={() => onChangeLang('en')}
          >
            English
          </button>
          <button
            type="button"
            class="btn"
            class:btn-accent={lang === 'fr'}
            onclick={() => onChangeLang('fr')}
          >
            Français
          </button>
        </div>
      </div>
    {:else}
      <!-- Diagnostics pane -->
      <div class="panel glass-panel">
        <h2 class="t-headline">{translate(lang, 'settings.diagEngine')}</h2>
        <div class="kv-list">
          <div class="kv">
            <span>Lexis Host</span>
            <strong class="mono">v{bootstrap?.version ?? '0.1.0'}</strong>
          </div>
          <div class="kv">
            <span>V8 Execution</span>
            <strong class="mono">
              {bootstrap?.capabilities.jitless
                ? translate(lang, 'settings.diagModeJitless')
                : translate(lang, 'settings.diagModeJit')}
            </strong>
          </div>
          <div class="kv">
            <span>Media Transport</span>
            <strong class="mono">
              {bootstrap?.capabilities.app_source
                ? translate(lang, 'settings.diagAppSource')
                : translate(lang, 'settings.diagFallbackHttp')}
            </strong>
          </div>
          <div class="kv">
            <span>{translate(lang, 'settings.diagHealth')}</span>
            <strong class="mono">{bootstrap?.health.ok ? 'OK' : 'Degraded'}</strong>
          </div>
          <div class="kv">
            <span>Library Index</span>
            <strong class="mono t-tabular">
              {bootstrap?.counts.movies ?? 0} movies · {bootstrap?.counts.shows ?? 0} series
            </strong>
          </div>
        </div>
      </div>

      <div class="panel glass-panel">
        <h2 class="t-headline">{translate(lang, 'settings.diagCodecs')}</h2>
        <div class="kv-list">
          {#each codecProbes as probe (probe.label)}
            <div class="kv">
              <span>{probe.label}</span>
              <strong class="mono" class:ok-inline={probe.result === 'probably'}>
                {probe.result}
              </strong>
            </div>
          {/each}
        </div>
      </div>

      {#if bootstrap?.tmdb_attribution}
        <p class="muted attrib">{bootstrap.tmdb_attribution}</p>
      {/if}
    {/if}
  </section>
</div>

<style>
  .settings-screen {
    padding: calc(var(--nav-height) + var(--s24)) var(--gutter) var(--s64);
    display: grid;
    grid-template-columns: 230px minmax(0, 1fr);
    gap: var(--s40);
    max-width: 1120px;
  }

  .sidebar {
    display: flex;
    flex-direction: column;
    gap: var(--s24);
  }

  .sidebar h1 {
    margin: 0;
  }

  .pane-nav {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .pane-btn {
    padding: 12px 16px;
    border-radius: var(--radius-row);
    text-align: left;
    font-size: 14.5px;
    font-weight: 600;
    color: var(--text-secondary);
    background: transparent;
    border: 1px solid transparent;
    transition:
      background-color var(--dur-focus) var(--ease-calm),
      color var(--dur-focus) var(--ease-calm);
  }

  .pane-btn.active {
    background: var(--glass-accented);
    border-color: rgba(182, 156, 255, 0.35);
    color: var(--white);
  }

  .pane-btn:hover,
  .pane-btn:focus-visible {
    outline: none;
    background: var(--white);
    color: var(--on-white);
  }

  .pane-content {
    display: flex;
    flex-direction: column;
    gap: var(--s24);
  }

  .panel {
    padding: 22px 24px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .panel h2,
  .panel h3 {
    margin: 0;
  }

  .panel-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
  }

  .source-list {
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--glass-rule);
  }

  .source-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 14px 0;
    border-bottom: 1px solid var(--glass-rule);
  }

  .source-row:last-child {
    border-bottom: none;
    padding-bottom: 0;
  }

  .source-meta {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }

  .jf-form {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .jf-creds {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .jf-creds .field {
    flex: 1 1 180px;
  }

  .detail,
  .sub,
  .muted {
    margin: 0;
    font-size: 13.5px;
    color: var(--text-secondary);
    word-break: break-word;
  }

  .sub {
    color: var(--text-muted);
    font-size: 12.5px;
  }

  .inline-form {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .inline-form .field {
    flex: 1 1 280px;
  }

  .plex-box {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
  }

  .plex-code {
    font-family: var(--font-mono);
    font-size: 32px;
    font-weight: 800;
    letter-spacing: 0.22em;
    color: var(--accent);
    padding: 10px 18px;
    border-radius: var(--radius-row);
    background: var(--glass-well);
    border: 1px solid var(--hairline);
  }

  .chip-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  .space-top {
    margin-top: 12px !important;
  }

  .kv-list {
    display: flex;
    flex-direction: column;
  }

  .kv {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 16px;
    padding: 10px 0;
    border-bottom: 1px solid var(--glass-rule);
    font-size: 14px;
    color: var(--text-secondary);
  }

  .kv:last-child {
    border-bottom: none;
  }

  .mono {
    font-family: var(--font-mono);
    font-size: 13px;
    color: var(--white);
  }

  .status-line {
    margin: 0;
    font-size: 13px;
    color: var(--accent);
  }

  .ok-inline {
    color: var(--accent);
  }

  .err-inline {
    font-size: 13px;
    color: var(--error);
  }

  .error-banner {
    padding: 12px 16px;
    border-radius: var(--radius-row);
    background: rgba(255, 107, 107, 0.12);
    border: 1px solid rgba(255, 107, 107, 0.38);
    color: var(--error);
    font-size: 14px;
  }

  .attrib {
    font-size: 12px;
    color: var(--text-muted);
  }

  @media (max-width: 760px) {
    .settings-screen {
      grid-template-columns: 1fr;
    }
    .pane-nav {
      flex-direction: row;
      flex-wrap: wrap;
    }
  }
</style>
