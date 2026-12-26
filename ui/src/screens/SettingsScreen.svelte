<script module lang="ts">
  // read the first time the Sound card shows, once per app: an AudioContext starts the audio output
  let channelsRead: number | undefined;
  function outputChannels(): number {
    if (channelsRead === undefined) {
      channelsRead = 0;
      try {
        const ctx = new AudioContext();
        channelsRead = ctx.destination.maxChannelCount;
        void ctx.close();
      } catch {
        // an engine without Web Audio says nothing of the output
      }
    }
    return channelsRead;
  }
</script>

<script lang="ts">
  import { tick } from 'svelte';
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
  const GLYPH_CHEVRON = 'M9 5l7 7-7 7';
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
  // null on the categories, 'pane' in the category opened (told apart only where one column shows), then
  // 'add' or the id of the source opened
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
      await go('pane');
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
      await go('pane');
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
      await go('pane');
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
      await go('pane');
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
        return translate(lang, 'settings.audioDecoded');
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

  let screenEl = $state<HTMLElement>();
  let paneEl = $state<HTMLElement | null>(null);
  const deep = $derived(depth !== null && depth !== 'pane');

  // a depth lands the focus on what it shows: the category, or the pane's first control, else its way back
  async function go(to: string | null) {
    depth = to;
    armedRemoveId = null;
    await tick();
    const target = to
      ? (paneEl?.querySelector<HTMLElement>(':is(button, input):not(.back, :disabled)') ?? paneEl?.querySelector<HTMLElement>('.back'))
      : screenEl?.querySelector<HTMLElement>('.cat[aria-current]');
    if (to) window.scrollTo({ top: 0, behavior: 'instant' });
    target?.focus();
  }

  function pick(p: Pane) {
    if (pane !== p) depth = null;
    pane = p;
  }

  async function openPane(p: Pane) {
    pick(p);
    if (deep) return go('pane');
    depth = 'pane';
    await tick();
    // beside its pane the category keeps the focus; where the pane takes its place it cannot
    if (!screenEl?.querySelector('.sidebar')?.checkVisibility()) await go('pane');
  }

  const goUp = () => go(deep ? 'pane' : null);

  // Back closes a depth, then leaves the pane for its category, before it leaves the screen.
  $effect(() => {
    const back = (e: Event) => {
      if (!deep && !paneEl?.contains(document.activeElement)) return;
      void goUp();
      e.preventDefault();
    };
    screenEl?.addEventListener('back', back);
    return () => screenEl?.removeEventListener('back', back);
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
</script>

{#snippet glyph(d: string)}
  <svg viewBox="0 0 24 24" aria-hidden="true"><path {d} /></svg>
{/snippet}

<!-- a pane is shown by the focus; a door to another screen (open) only by a press. The screen opens with
     the remote on the category shown, as tvOS lands its default focus when the tab is selected -->
{#snippet category(label: string, sub: string, d: string, current: boolean, pick: () => void, open = pick)}
  <!-- svelte-ignore a11y_autofocus -->
  <button type="button" class="cat lit" aria-current={current || undefined} autofocus={current} onfocus={pick} onclick={open}>
    {@render glyph(d)}
    <span class="cat-text">
      <span class="cat-label">{label}</span>
      <span class="cat-sub">{sub}</span>
    </span>
    <span class="into">{@render glyph(GLYPH_CHEVRON)}</span>
  </button>
{/snippet}

<!-- one labelled row of a settings card: the picked word stands on a lighter pill -->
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

<div class="settings-screen" class:open={depth !== null} bind:this={screenEl}>
  <aside class="sidebar" data-focus-section>
    <h1 class="t-title">{translate(lang, 'settings.title')}</h1>
    {#each PANES as [p, d] (p)}
      {@render category(translate(lang, `settings.${p}`), summary(p), d, pane === p, () => pick(p), () => openPane(p))}
    {/each}
    <div class="proposals">
      {@render category(translate(lang, 'settings.recoStats'), translate(lang, 'settings.recoStatsSummary'), GLYPH_LIST, false, () => {}, onOpenStats)}
    </div>
  </aside>

  <section class="pane-content" bind:this={paneEl} data-focus-section>
    <button type="button" class="back lit" class:deep onclick={goUp}>
      {@render glyph(GLYPH_CHEVRON)}
      {translate(lang, deep ? 'settings.sources' : 'settings.title')}
    </button>
    {#if actionError}
      <div class="error-banner" role="alert">{actionError}</div>
    {/if}

    {#if pane === 'sources' && depth === 'add'}
      <h2 class="pane-title t-title">{translate(lang, 'settings.addSource')}</h2>
      <p class="pane-sub">{translate(lang, 'settings.addSourceKind')}</p>
      <div class="segmented kinds" role="group" aria-label={translate(lang, 'settings.addSourceKind')}>
        {#each ['local', 'jellyfin', 'plex'] as const as k (k)}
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
      <h2 class="pane-title t-title">{openSource.name || openSource.id}</h2>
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
          <h2 class="pane-title t-title">{translate(lang, 'settings.sources')}</h2>
          {#if sources.length > 0}
            <p class="pane-sub">
              {translate(lang, 'settings.headerCounts', {
                titles: sources.reduce((n, s) => n + s.titles, 0),
                sources: sources.length,
              })}
            </p>
          {/if}
        </div>
        <button type="button" class="btn" onclick={() => go('add')}>
          {@render glyph(GLYPH_PLUS)}
          {translate(lang, 'settings.addSource')}
        </button>
      </div>

      {#if sourcesData && sources.length === 0}
        <p class="muted">{translate(lang, 'settings.noSources')}</p>
      {/if}
      {#each sources as src (src.id)}
        <button type="button" class="source ringed" class:failed={src.last_error} onclick={() => go(src.id)}>
          <span class="well">{@render glyph(src.module === 'local' ? GLYPH_FOLDER : PANES[0][1])}</span>
          <span class="source-text">
            <span class="source-name">{src.name || src.id}</span>
            <span class="muted">{translate(lang, `sourceModule.${src.module}.label`)} · {src.detail}</span>
            {#if src.last_error}<span class="err-inline">{src.last_error}</span>{/if}
          </span>
          <span class="source-end">
            <span class="state">{scanState(src)}</span>
            {#if src.last_scan}<span class="muted">{translate(lang, 'settings.holds', { titles: src.titles, files: src.files })}</span>{/if}
          </span>
        </button>
      {/each}

      {#if sources.length > 0}
        <div class="actions">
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
      <h2 class="pane-title t-title">{translate(lang, 'settings.recommendations')}</h2>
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
      </div>
    {:else if pane === 'room'}
      {@const channels = outputChannels()}
      <h2 class="pane-title t-title">{translate(lang, 'settings.room')}</h2>
      <!-- a page decodes every track and reads neither the HDMI route nor the last film's sound: only the channels the output takes -->
      <div class="setting-card">
        <h3>{translate(lang, 'settings.roomSound')}</h3>
        {#if channels}<p class="muted">{translate(lang, 'settings.roomSoundOther', { channels })}</p>{/if}
      </div>
    {:else if pane === 'language'}
      <h2 class="pane-title t-title">{translate(lang, 'settings.language')}</h2>
      <div class="setting-card">
        {@render setting(
          'settings.languageInterface',
          'settings.languageCaption',
          languageNames,
          language,
          (l) => onChangeLang(l as LangChoice),
        )}
      </div>
    {:else}
      <h2 class="pane-title t-title">{translate(lang, 'settings.diagnostics')}</h2>
      <form class="setting-card" onsubmit={saveTmdb}>
        <h3>{translate(lang, 'settings.tmdb')}</h3>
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
        <button type="button" class="btn" disabled={busy} onclick={() => triggerEmbeddings()}>
          {translate(lang, 'settings.embeddingsDownload')}
        </button>
      </div>
      {#if bootstrap?.tmdb_attribution}
        <p class="attrib t-label">{bootstrap.tmdb_attribution}</p>
      {/if}
    {/if}
  </section>
</div>

<style>
  .settings-screen {
    padding: calc(var(--nav-height) + var(--s40)) var(--gutter) var(--s64);
    display: grid;
    grid-template-columns: 25rem minmax(0, 1fr);
    gap: var(--s64);
  }

  .sidebar,
  .pane-content,
  .cat-text,
  .source-text,
  .source-end,
  .setting-words {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .sidebar {
    gap: 0.25rem;
  }

  .sidebar h1 {
    margin: 0 0 var(--s16) var(--s16);
  }

  .proposals {
    margin-top: var(--s16);
    padding-top: var(--s16);
    border-top: 1px solid var(--glass-rule);
  }

  svg {
    flex: none;
    width: 1.75rem;
    height: 1.75rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .cat {
    display: flex;
    align-items: center;
    gap: 1.25rem;
    width: 100%;
    padding: 0.875rem var(--s16);
    border-radius: var(--radius-row);
    color: var(--text-secondary);
    text-align: left;
  }

  .cat-text {
    flex: 1;
    gap: 0.25rem;
  }

  .cat-label {
    font-size: var(--type-body);
    font-weight: 500;
    letter-spacing: -0.014em;
    color: var(--text);
  }

  .cat-sub {
    font-size: var(--type-label);
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .cat[aria-current] {
    background: var(--glass-control);
  }

  .cat:is(:focus-visible, :hover) :is(.cat-label, .cat-sub) {
    color: inherit;
  }

  .into {
    display: none;
  }

  .pane-content {
    gap: var(--s24);
  }

  /* beside the categories only a depth needs its way back */
  .back:not(.deep) {
    display: none;
  }

  .back {
    display: flex;
    align-items: center;
    align-self: flex-start;
    gap: var(--s8);
    margin: -0.5rem 0 -0.5rem -1rem;
    padding: 0.5rem 1.25rem 0.5rem 0.75rem;
    border-radius: var(--radius-pill);
    color: var(--text-secondary);
    font-size: var(--type-caption);
  }

  .back svg {
    transform: scaleX(-1);
  }

  .pane-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s16) var(--s24);
  }

  .pane-title,
  .pane-sub,
  .muted,
  .attrib,
  .err-inline,
  h3 {
    margin: 0;
  }

  .pane-sub,
  .muted {
    color: var(--text-muted);
    line-height: 1.35;
    overflow-wrap: anywhere;
  }

  .pane-sub {
    margin-top: var(--s8);
  }

  .pane-content > .pane-sub {
    margin-top: calc(-1 * var(--s16));
  }

  /* the one surface of a pane: a group of rows */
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

  .well {
    color: var(--text-secondary);
  }

  .source.failed :is(.well, .state),
  .err-inline {
    color: var(--error);
  }

  .source-text,
  .source-end,
  .setting-words {
    gap: var(--s8);
  }

  .source-end {
    align-items: flex-end;
  }

  .source-name,
  .setting-label,
  h3 {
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
    gap: var(--s16) var(--s24);
  }

  /* one column: the arrows go down a form in its order, left and right staying the text's own */
  .setting-card .field {
    max-width: 44rem;
  }

  .plex-code {
    font-family: var(--font-mono);
    font-size: 3.5rem;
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

  .setting-words {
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
    color: var(--text-secondary);
  }

  .segmented .chip:not(.active) {
    background: none;
    box-shadow: none;
  }

  .segmented .chip.active {
    color: var(--white);
  }

  /* one column: the categories, or the pane of the one opened */
  @media (max-width: 900px) {
    .settings-screen {
      grid-template-columns: minmax(0, 1fr);
    }

    .settings-screen:not(.open) .pane-content,
    .open .sidebar {
      display: none;
    }

    .cat[aria-current] {
      background: none;
    }

    .into,
    .back:not(.deep) {
      display: flex;
    }

    .into {
      color: var(--text-muted);
    }

    .into svg {
      width: 1.5rem;
      height: 1.5rem;
    }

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

    .source {
      grid-template-columns: auto minmax(0, 1fr);
    }

    .source-end {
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
