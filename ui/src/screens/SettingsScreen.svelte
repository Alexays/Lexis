<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatRelativeTime } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type {
    BootstrapResponse,
    Lang,
    LangChoice,
    PlexChoice,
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
  }

  let { lang, bootstrap, onChangeLang, onRefreshBootstrap, onOpenStats }: Props = $props();
  // the system first and chosen until a language is pinned, as tvOS offers them
  let language = $derived<LangChoice>(bootstrap?.prefs.language ?? lang);
  let languageNames = $derived([
    ['system', translate(lang, 'settings.languageSystem')],
    ['fr', 'Français'],
    ['en', 'English'],
  ]);

  type Pane = 'sources' | 'room' | 'language' | 'recommendations' | 'diagnostics';
  const GLYPH_LIST = 'M9 6h11M9 12h11M9 18h11M4.5 6h.01M4.5 12h.01M4.5 18h.01';
  const GLYPH_PLUS = 'M12 5v14M5 12h14';
  const GLYPH_FOLDER = 'M3 7.5A2.5 2.5 0 0 1 5.5 5H9l2 2h7.5A2.5 2.5 0 0 1 21 9.5v7a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 16.5z';
  const PANES: [Pane, string][] = [
    ['sources', 'M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01'],
    ['room', 'M3 4h18v12H3zM8 20h8M12 16v4'],
    ['language', 'M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM3 12h18M12 3c3.5 3.5 3.5 14.5 0 18M12 3c-3.5 3.5-3.5 14.5 0 18'],
    ['recommendations', 'M12 3l2 6 6 2-6 2-2 6-2-6-6-2 6-2zM19 3v4M17 5h4'],
    ['diagnostics', 'M3 12h4l3-8 4 16 3-8h4'],
  ];
  let pane = $state<Pane>('sources');
  // the pane's depth: 'add', or the id of the source opened
  let depth = $state<string | null>(null);
  let kind = $state<'local' | 'jellyfin' | 'plex'>('local');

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
      depth = null;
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
      depth = null;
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
      depth = null;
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
      depth = null;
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

  async function setPref(patch: Parameters<typeof api.patchPrefs>[0]) {
    try {
      await api.patchPrefs(patch);
      await onRefreshBootstrap();
    } catch {
      // Ignore
    }
  }

  let openSource = $derived(sourcesData?.sources.find((s) => s.id === depth));
  let newestScan = $derived(Math.max(0, ...(sourcesData?.sources ?? []).map((s) => s.last_scan ?? 0)));

  function scanState(src: SourceInfo): string {
    return src.last_scan
      ? translate(lang, 'settings.lastScan', { when: formatRelativeTime(src.last_scan, lang) })
      : translate(lang, 'settings.neverScanned');
  }

  /** The line under a category's name: the state of what it holds. */
  function summary(p: Pane): string {
    const sources = sourcesData?.sources ?? [];
    switch (p) {
      case 'sources': {
        if (sources.length === 0) return translate(lang, 'settings.noSourcesSummary');
        const failed = sources.filter((s) => s.last_error).length;
        const n = sources.length;
        if (failed > 0) return translate(lang, 'settings.sourcesSummaryFailing', { n, failed });
        return translate(lang, sources.some((s) => !s.last_scan) ? 'settings.sourcesSummaryPending' : 'settings.sourcesSummary', { n });
      }
      case 'room':
        return translate(lang, bootstrap?.prefs.audio_route === 'decoded' ? 'settings.audioDecoded' : 'settings.audioBitstream');
      case 'language':
        return languageNames.find(([c]) => c === language)?.[1] ?? '';
      case 'recommendations': {
        const reach = bootstrap?.step_aside_reach;
        return translate(lang, reach === 'close' ? 'settings.stepAsideClose' : reach === 'far' ? 'settings.stepAsideFar' : 'settings.stepAsideDefault');
      }
      case 'diagnostics': {
        const phase = sourcesData?.pass_run.phase ?? 'idle';
        return translate(lang, phase === 'idle' ? 'settings.passIdle' : phase === 'done' ? 'settings.passDone' : 'settings.passRunning');
      }
    }
  }

  // Back closes a depth, then leaves the pane for its category, before it leaves the screen.
  let screenEl = $state<HTMLElement>();
  let paneEl = $state<HTMLElement | null>(null);
  $effect(() => {
    const back = (e: Event) => {
      if (depth) depth = null;
      else if (paneEl?.contains(document.activeElement)) screenEl?.querySelector<HTMLElement>('.cat[aria-current]')?.focus();
      else return;
      e.preventDefault();
    };
    screenEl?.addEventListener('back', back);
    return () => screenEl?.removeEventListener('back', back);
  });

  // a depth opened or closed lands the focus in the pane, on its first source or control
  let depthSeen: string | null = null;
  $effect(() => {
    if (depth === depthSeen) return;
    depthSeen = depth;
    paneEl?.querySelector<HTMLElement>('.source, button, input')?.focus();
  });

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

  // the channels the output takes, read once the pane is shown: a page decodes every track, Dolby included
  let outputChannels = $state(0);
  $effect(() => {
    if (pane !== 'room' || outputChannels || typeof AudioContext !== 'function') return;
    try {
      const ctx = new AudioContext();
      outputChannels = ctx.destination.maxChannelCount;
      void ctx.close();
    } catch {
      // an engine without Web Audio says nothing of the output
    }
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

{#snippet glyph(d: string)}
  <svg viewBox="0 0 24 24" aria-hidden="true"><path {d} /></svg>
{/snippet}

<!-- a pane is shown by the focus; a door to another screen (open) only by a press. The screen opens with
     the remote on the category shown, as tvOS lands its default focus when the tab is selected -->
{#snippet category(label: string, sub: string, d: string, current: boolean, pick: () => void, open = pick)}
  <!-- svelte-ignore a11y_autofocus -->
  <button type="button" class="cat lit" aria-current={current || undefined} autofocus={current} onfocus={pick} onclick={open}>
    <span class="well">{@render glyph(d)}</span>
    <span class="cat-text">
      <span class="cat-label">{label}</span>
      <span class="cat-sub">{sub}</span>
    </span>
  </button>
{/snippet}

<!-- one labelled row of a settings card: the picked word wears the accent -->
{#snippet setting(label: string, caption: string, options: string[][], selected: string | undefined, pick: (value: string) => void)}
  <div class="setting">
    <div class="setting-words">
      <span class="setting-label">{translate(lang, label)}</span>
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

<div class="settings-screen" bind:this={screenEl}>
  <aside class="sidebar" data-focus-section>
    <h1 class="t-title">{translate(lang, 'settings.title')}</h1>
    {#each PANES as [p, d] (p)}
      {@render category(translate(lang, `settings.${p}`), summary(p), d, pane === p, () => {
        if (pane !== p) depth = null;
        pane = p;
      })}
    {/each}
    <div class="proposals">
      {@render category(translate(lang, 'settings.recoStats'), translate(lang, 'settings.recoStatsSummary'), GLYPH_LIST, false, () => {}, onOpenStats)}
    </div>
  </aside>

  <section class="pane-content" bind:this={paneEl} data-focus-section>
    {#if actionError}
      <div class="error-banner" role="alert">{actionError}</div>
    {/if}

    {#if pane === 'sources' && depth === 'add'}
      <h2 class="pane-title">{translate(lang, 'settings.addSource')}</h2>
      <p class="pane-sub">{translate(lang, 'settings.addSourceKind')}</p>
      <div class="kinds">
        {#each ['local', 'jellyfin', 'plex'] as const as k (k)}
          <button type="button" class="chip" class:active={kind === k} aria-current={kind === k || undefined} onclick={() => (kind = k)}>
            {translate(lang, `sourceModule.${k}.label`)}
          </button>
        {/each}
      </div>

      {#if kind === 'local'}
        <form class="panel glass-panel inline-form" onsubmit={addLocal}>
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
        <form class="panel glass-panel jf-form" onsubmit={addJellyfin}>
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
          </div>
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
        <div class="panel glass-panel">
          {#if plexState === 'idle' || plexState === 'expired'}
            {#if plexState === 'expired'}<p class="err-inline">{translate(lang, 'settings.plexExpired')}</p>{/if}
            <button type="button" class="btn btn-primary" disabled={busy} onclick={startPlexLink}>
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
          {:else}
            <p class="muted">{translate(lang, 'settings.plexInstruction')}</p>
            <div class="plex-code t-tabular">{plexCode}</div>
            <p class="muted">
              {translate(lang, plexState === 'probing' ? 'settings.plexProbing' : 'settings.plexWaiting')}
            </p>
            <button type="button" class="btn" onclick={cancelPlexLink}>{translate(lang, 'common.cancel')}</button>
          {/if}
        </div>
      {/if}
    {:else if pane === 'sources' && openSource}
      <h2 class="pane-title">{openSource.name || openSource.id}</h2>
      <p class="pane-sub">{openSource.detail}</p>
      <p class="pane-sub">{translate(lang, 'settings.holds', { titles: openSource.titles, files: openSource.files })}</p>
      <p class="pane-sub">{scanState(openSource)}</p>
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
    {:else if pane === 'sources'}
      {@const sources = sourcesData?.sources ?? []}
      <div class="pane-head">
        <div>
          <h2 class="pane-title">{translate(lang, 'settings.sources')}</h2>
          {#if sources.length > 0}
            <p class="pane-sub">
              {translate(lang, 'settings.headerCounts', {
                titles: sources.reduce((n, s) => n + s.titles, 0),
                sources: sources.length,
              })}
            </p>
          {/if}
        </div>
        <button type="button" class="btn" onclick={() => (depth = 'add')}>
          {@render glyph(GLYPH_PLUS)}
          {translate(lang, 'settings.addSource')}
        </button>
      </div>

      {#if sourcesData && sources.length === 0}
        <p class="muted">{translate(lang, 'settings.noSources')}</p>
      {/if}
      {#each sources as src (src.id)}
        <button type="button" class="source ringed" class:failed={src.last_error} onclick={() => (depth = src.id)}>
          <span class="well">{@render glyph(src.module === 'local' ? GLYPH_FOLDER : PANES[0][1])}</span>
          <span class="source-text">
            <span class="source-name">{src.name || src.id}</span>
            <span class="muted">{translate(lang, `sourceModule.${src.module}.label`)} · {src.detail}</span>
            {#if src.last_error}<span class="err-inline">{src.last_error}</span>{/if}
            {#if src.last_scan}
              <span class="chips">
                <span>{translate(lang, 'settings.titlesCount', { n: src.titles })}</span>
                <span>{translate(lang, 'settings.filesCount', { n: src.files })}</span>
              </span>
            {/if}
          </span>
          <span class="state">{scanState(src)}</span>
        </button>
      {/each}

      {#if sources.length > 0}
        <div class="actions row">
          <button type="button" class="btn" disabled={busy || Boolean(sourcesData?.scan_progress)} onclick={() => triggerScan(false)}>
            {translate(lang, sourcesData?.scan_progress ? 'settings.scanning' : 'settings.scanAll')}
          </button>
          {#if sourcesData?.scan_progress}
            <span class="muted t-tabular">
              {sourcesData.scan_progress.sources_done} / {sourcesData.scan_progress.sources_total} · {sourcesData.scan_progress.current_source}
            </span>
          {:else if newestScan}
            <span class="muted">{translate(lang, 'settings.lastFullScan', { when: formatRelativeTime(newestScan, lang) })}</span>
          {/if}
        </div>
      {/if}
    {:else if pane === 'recommendations'}
      <h2 class="pane-title">{translate(lang, 'settings.recommendations')}</h2>
      <div class="setting-card glass-panel">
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
      </div>
    {:else if pane === 'room'}
      {@const prefs = bootstrap?.prefs}
      {@const onOff = [['true', translate(lang, 'settings.videoUpscalingOn')], ['false', translate(lang, 'settings.videoUpscalingOff')]]}
      <h2 class="pane-title">{translate(lang, 'settings.room')}</h2>
      <div class="setting-card glass-panel">
        {@render setting('settings.videoUpscaling', 'settings.videoCaption', onOff, prefs && String(prefs.upscaling), (v) =>
          setPref({ upscaling: v === 'true' }),
        )}
        <hr />
        {@render setting('settings.videoNeuralUpscaling', 'settings.videoNeuralUpscalingCaption', onOff, prefs && String(prefs.neural_upscaling), (v) =>
          setPref({ neural_upscaling: v === 'true' }),
        )}
        <hr />
        {@render setting(
          'settings.videoDolbyVision',
          'settings.videoDolbyVisionCaption',
          [['true', translate(lang, 'settings.videoDolbyVisionOn')], ['false', translate(lang, 'settings.videoDolbyVisionOff')]],
          prefs && String(prefs.dolby_vision),
          (v) => setPref({ dolby_vision: v === 'true' }),
        )}
        <hr />
        {@render setting(
          'settings.audioOutput',
          'settings.audioCaption',
          [['system', translate(lang, 'settings.audioBitstream')], ['decoded', translate(lang, 'settings.audioDecoded')]],
          prefs?.audio_route,
          (v) => setPref({ audio_route: v as 'system' | 'decoded' }),
        )}
      </div>
      <!-- a page reads neither the HDMI route nor the last film's sound: only the channels the output takes -->
      <div class="setting-card glass-panel">
        <h3>{translate(lang, 'settings.roomSound')}</h3>
        {#if outputChannels}<p class="muted">{translate(lang, 'settings.roomSoundOther', { channels: outputChannels })}</p>{/if}
        {#if prefs?.audio_route === 'decoded'}<p class="muted">{translate(lang, 'settings.roomSoundConverted')}</p>{/if}
      </div>
    {:else if pane === 'language'}
      <h2 class="pane-title">{translate(lang, 'settings.language')}</h2>
      <div class="setting-card glass-panel">
        {@render setting(
          'settings.languageInterface',
          'settings.languageCaption',
          languageNames,
          language,
          (l) => onChangeLang(l as LangChoice),
        )}
      </div>
    {:else}
      <h2 class="pane-title">{translate(lang, 'settings.diagnostics')}</h2>
      <div class="diag">
        <form class="setting-card glass-panel" onsubmit={saveTmdb}>
          <div class="card-head">
            <h3>{translate(lang, 'settings.tmdb')}</h3>
            {#if sourcesData?.has_tmdb_key}<span class="stored">{translate(lang, 'settings.tokenStoredShort')}</span>{/if}
          </div>
          <p class="muted">{translate(lang, sourcesData?.has_tmdb_key ? 'settings.tmdbStored' : 'settings.tmdbMissing')}</p>
          <p class="muted">{translate(lang, 'settings.tmdbHint')}</p>
          <input class="field" type="password" bind:value={tmdbInput} aria-label={translate(lang, 'settings.tmdbField')} placeholder={translate(lang, 'settings.tmdbField')} />
          <div class="actions row">
            <button type="submit" class="btn" disabled={busy || !tmdbInput.trim()}>{translate(lang, 'settings.saveTmdb')}</button>
            {#if sourcesData?.has_tmdb_key}
              <button type="button" class="btn" disabled={busy} onclick={clearTmdb}>{translate(lang, 'settings.removeTmdb')}</button>
            {/if}
          </div>
          {#if tmdbSaved}<p class="ok-inline">{translate(lang, 'settings.tmdbStored')}</p>{/if}
          <p class="muted">{translate(lang, 'settings.tmdbRemoveHint')}</p>
        </form>
        <div class="setting-card glass-panel">
          <h3>{translate(lang, 'settings.library')}</h3>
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
            <p class="muted">{translate(lang, 'settings.encoder')}: {sourcesData.encoder || 'small'}</p>
          {/if}
          <div class="actions row">
            <button type="button" class="btn" disabled={busy} onclick={() => triggerEmbeddings()}>
              {translate(lang, 'settings.embeddingsDownload')}
            </button>
          </div>
        </div>
      </div>
      <div class="setting-card glass-panel">
        <h3>{translate(lang, 'settings.diagEngine')}</h3>
        <dl>
        {#each [
          ['Lexis Host', `v${bootstrap?.version ?? '0.1.0'}`],
          ['V8', translate(lang, bootstrap?.capabilities.jitless ? 'settings.diagModeJitless' : 'settings.diagModeJit')],
          ['Media', translate(lang, bootstrap?.capabilities.app_source ? 'settings.diagAppSource' : 'settings.diagFallbackHttp')],
          [translate(lang, 'settings.diagHealth'), bootstrap?.health.ok ? 'OK' : 'Degraded'],
          [translate(lang, 'settings.library'), `${bootstrap?.counts.movies ?? 0} ${translate(lang, 'nav.movies')} · ${bootstrap?.counts.shows ?? 0} ${translate(lang, 'nav.series')}`],
          ...codecProbes.map((p) => [p.label, p.result]),
        ] as [name, value] (name)}
          <div class="kv"><dt>{name}</dt><dd>{value}</dd></div>
        {/each}
        </dl>
      </div>
      {#if bootstrap?.tmdb_attribution}
        <p class="muted attrib">{bootstrap.tmdb_attribution}</p>
      {/if}
    {/if}
  </section>
</div>

<style>
  /* the column 340 wide at the gutter, the pane 80 to its right and at most 1240 wide */
  .settings-screen {
    padding: calc(var(--nav-height) + var(--s40)) var(--gutter) var(--s64);
    display: grid;
    grid-template-columns: 340px minmax(0, 1240px);
    gap: var(--gutter);
  }

  .sidebar {
    display: flex;
    flex-direction: column;
    gap: var(--s8);
  }

  .sidebar h1 {
    margin: 0 0 var(--s16) var(--s16);
  }

  .proposals {
    margin-top: var(--s24);
  }

  svg {
    width: 24px;
    height: 24px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .cat,
  .source {
    display: flex;
    align-items: center;
    gap: var(--s16);
    width: 100%;
    padding: var(--s16);
    border-radius: var(--radius-row);
    background: var(--glass-control);
    text-align: left;
  }

  .well {
    flex: none;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--radius-card);
    background: rgba(244, 241, 250, 0.06);
    color: var(--text-secondary);
  }

  .cat-text,
  .source-text {
    display: flex;
    flex-direction: column;
    gap: var(--s8);
    min-width: 0;
  }

  .cat-label {
    font-size: var(--type-body);
    line-height: 34px;
  }

  .cat-sub {
    font-size: var(--type-caption-compact);
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .cat[aria-current] {
    background: var(--lit-accent);
    color: var(--on-accent);
  }

  .cat[aria-current] .well {
    background: rgba(26, 16, 48, 0.16);
    color: var(--on-accent);
  }

  .cat[aria-current] .cat-sub,
  .cat:focus-visible .cat-sub {
    color: inherit;
    opacity: 0.7;
  }

  .cat:focus-visible .well {
    background: rgba(11, 11, 15, 0.1);
    color: inherit;
  }

  .pane-content {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--s16);
  }

  .pane-content > * {
    width: 100%;
  }

  .kinds {
    width: auto;
  }

  .pane-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s24);
    margin-bottom: var(--s8);
  }

  .pane-title {
    margin: 0;
    font-size: var(--type-title);
    font-weight: 700;
    letter-spacing: -0.5px;
    color: var(--white);
  }

  .pane-sub {
    margin: 0;
    color: var(--text-muted);
  }

  .source {
    align-items: flex-start;
    gap: var(--s24);
    padding: var(--s24);
    border-radius: var(--radius-card);
    background: var(--glass-panel);
    border: 1px solid var(--glass-rule);
    font-size: var(--type-caption);
  }

  .source .well {
    width: 56px;
    height: 56px;
    border-radius: var(--radius-row);
    background: var(--glass-rule);
  }

  .source.failed .well,
  .source.failed .state {
    color: var(--error);
  }

  .source-text {
    flex: 1;
    gap: 0;
  }

  .source-name {
    font-size: var(--type-body);
    color: var(--text);
  }

  .source-text .muted,
  .source-text .err-inline {
    margin-top: var(--s8);
  }

  .chips {
    display: flex;
    gap: var(--s16);
    margin-top: var(--s16);
  }

  .chips span {
    padding: var(--s8) var(--s16);
    border-radius: var(--radius-pill);
    background: var(--glass-panel);
    border: 1px solid var(--glass-rule);
    font-size: var(--type-caption-compact);
    color: var(--text-secondary);
  }

  .state {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--s16);
    margin-top: var(--s16);
    color: var(--text-secondary);
  }

  .state::before {
    content: '';
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
  }

  .source:focus-visible .state,
  .source:focus-visible .muted,
  .source:focus-visible .source-name {
    color: inherit;
  }

  .actions {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--s16);
    margin-top: var(--s24);
  }

  .actions.row {
    flex-direction: row;
    align-items: center;
    gap: var(--s24);
    margin-top: var(--s8);
  }

  .kinds {
    display: flex;
    gap: var(--s16);
  }

  .panel {
    padding: var(--s24);
    display: flex;
    flex-direction: column;
    gap: var(--s16);
  }

  .panel .btn {
    align-self: flex-start;
  }

  .inline-form {
    flex-direction: row;
    flex-wrap: wrap;
  }

  .inline-form .field {
    flex: 1 1 280px;
  }

  .jf-creds {
    display: flex;
    gap: var(--s16);
  }

  .jf-creds .field {
    flex: 1 1 0;
  }

  .muted {
    margin: 0;
    color: var(--text-muted);
    word-break: break-word;
  }

  .plex-code {
    align-self: flex-start;
    font-family: var(--font-mono);
    font-size: 44px;
    font-weight: 800;
    letter-spacing: 0.22em;
    color: var(--accent);
    padding: var(--s16) var(--s24);
    border-radius: var(--radius-row);
    background: var(--glass-well);
  }

  .kv {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--s16);
    padding: var(--s16) 0;
    border-bottom: 1px solid var(--glass-rule);
    color: var(--text-secondary);
  }

  .kv dd {
    color: var(--white);
  }

  .kv:last-child {
    border-bottom: none;
  }

  .ok-inline {
    color: var(--accent);
  }

  .err-inline {
    color: var(--error);
  }

  .error-banner {
    padding: var(--s16) var(--s24);
    border-radius: var(--radius-row);
    background: rgba(255, 107, 107, 0.12);
    border: 1px solid rgba(255, 107, 107, 0.38);
    color: var(--error);
  }

  .setting-card {
    max-width: 1100px;
    margin: 0;
    padding: var(--s24);
    display: flex;
    flex-direction: column;
    gap: var(--s8);
  }

  .setting-card hr {
    width: 100%;
    height: 1px;
    margin: var(--s16) 0;
    border: none;
    background: var(--glass-rule);
  }

  .setting {
    display: flex;
    align-items: center;
    gap: var(--s40);
  }

  .setting-words {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: var(--s8);
  }

  .setting-label,
  .setting-card h3 {
    margin: 0;
    font-size: var(--type-body);
    font-weight: 400;
    color: var(--text);
  }

  .setting-card h3 {
    font-weight: 600;
  }

  .segmented {
    flex: none;
    display: flex;
    gap: var(--s8);
    padding: var(--s8);
    border-radius: var(--radius-pill);
    background: var(--glass-panel);
  }

  .diag {
    display: flex;
    align-items: flex-start;
    gap: var(--s24);
  }

  .diag .setting-card {
    flex: 1 1 520px;
    max-width: 660px;
  }

  .card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s16);
    margin-bottom: var(--s8);
  }

  .stored {
    display: flex;
    align-items: center;
    gap: var(--s16);
    padding: var(--s8) var(--s16);
    border-radius: var(--radius-pill);
    background: var(--glass-panel);
    font-size: var(--type-caption-compact);
    color: var(--text-secondary);
  }

  .stored::before {
    content: '';
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
  }

  dl,
  dd {
    margin: 0;
  }

  .attrib {
    font-size: var(--type-caption-compact);
  }
</style>
