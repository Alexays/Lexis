<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatEpisodeLabel, formatTimecode, mediaBadges } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang, PlayResponse, SkipWindow } from '../lib/types.ts';
  import Badges from '../components/Badges.svelte';

  interface AudioTrackLike {
    id: string;
    label: string;
    language: string;
    enabled: boolean;
  }

  interface AudioTrackListLike extends ArrayLike<AudioTrackLike> {
    addEventListener?: (type: string, listener: EventListener) => void;
    removeEventListener?: (type: string, listener: EventListener) => void;
  }

  interface VideoWithTracks extends HTMLVideoElement {
    audioTracks?: AudioTrackListLike;
  }

  interface Props {
    lang: Lang;
    session: PlayResponse;
    jitless: boolean;
    onPlayNext: (titleId: number, fileId: number) => void;
    onClose: () => void;
  }

  let { lang, session, jitless, onPlayNext, onClose }: Props = $props();

  let videoEl = $state<VideoWithTracks | null>(null);
  let containerEl = $state<HTMLDivElement | null>(null);

  let playing = $state(false);
  let currentTime = $state(0);
  let duration = $state(0);
  let muted = $state(false);
  let volume = $state(1);
  let hudVisible = $state(true);
  let showStats = $state(false);
  let activeMenu = $state<'none' | 'audio' | 'subtitles'>('none');
  let playError = $state('');
  let statusBanner = $state('');

  // Track snapshots synced from HTMLVideoElement events
  let audioTracks = $state<{ index: number; label: string; enabled: boolean }[]>([]);
  let textTracks = $state<{ index: number; label: string; showing: boolean }[]>([]);

  // Playback diagnostics sampled lazily only when stats pill is visible & playing
  let totalFrames = $state(0);
  let droppedFrames = $state(0);
  let videoWidth = $state(0);
  let videoHeight = $state(0);

  // Up Next countdown state
  let upNextDismissed = $state(false);
  let upNextSeconds = $state<number | null>(null);

  let hideHudTimer: number | null = null;
  let statusBannerTimer: number | null = null;
  let lastReportedWall = 0;
  let stoppedSent = false;

  let mediaSrc = $derived(api.mediaUrl(session));
  let sidecarSubtitles = $derived(session.subtitles ?? []);
  let badges = $derived(mediaBadges(session.media));

  let activeSkip = $derived.by((): { kind: 'intro' | 'recap' | 'credits'; win: SkipWindow } | null => {
    const t = currentTime;
    if (session.intro && t >= session.intro.start_secs && t < session.intro.end_secs) {
      return { kind: 'intro', win: session.intro };
    }
    if (session.recap && t >= session.recap.start_secs && t < session.recap.end_secs) {
      return { kind: 'recap', win: session.recap };
    }
    if (session.credits && t >= session.credits.start_secs && t < session.credits.end_secs) {
      return { kind: 'credits', win: session.credits };
    }
    return null;
  });

  let showUpNext = $derived(
    Boolean(session.next_episode) &&
      !upNextDismissed &&
      duration > 30 &&
      (session.credits ? currentTime >= session.credits.start_secs : duration - currentTime <= 20),
  );

  function bumpHud() {
    hudVisible = true;
    if (hideHudTimer !== null) {
      window.clearTimeout(hideHudTimer);
      hideHudTimer = null;
    }
    if (playing && activeMenu === 'none') {
      hideHudTimer = window.setTimeout(() => {
        hudVisible = false;
        hideHudTimer = null;
      }, 3200);
    }
  }

  function syncTracks() {
    const v = videoEl;
    if (!v) return;
    const at = v.audioTracks;
    if (at && at.length > 0) {
      const list: { index: number; label: string; enabled: boolean }[] = [];
      for (let i = 0; i < at.length; i++) {
        const track = at[i];
        list.push({
          index: i,
          label: track.label || track.language || `Track ${i + 1}`,
          enabled: track.enabled,
        });
      }
      audioTracks = list;
    } else {
      audioTracks = [];
    }

    const tt = v.textTracks;
    const subs: { index: number; label: string; showing: boolean }[] = [];
    for (let i = 0; i < tt.length; i++) {
      const track = tt[i];
      if (track.kind === 'subtitles' || track.kind === 'captions') {
        subs.push({
          index: i,
          label: track.label || track.language || `Subtitles ${i + 1}`,
          showing: track.mode === 'showing',
        });
      }
    }
    textTracks = subs;
  }

  function sampleQuality() {
    const v = videoEl;
    if (!v) return;
    videoWidth = v.videoWidth;
    videoHeight = v.videoHeight;
    if (typeof v.getVideoPlaybackQuality === 'function') {
      const q = v.getVideoPlaybackQuality();
      totalFrames = q.totalVideoFrames;
      droppedFrames = q.droppedVideoFrames;
    }
  }

  function showStatus(text: string) {
    statusBanner = text;
    if (statusBannerTimer !== null) {
      window.clearTimeout(statusBannerTimer);
      statusBannerTimer = null;
    }
    statusBannerTimer = window.setTimeout(() => {
      statusBanner = '';
      statusBannerTimer = null;
    }, 1800);
  }

  function reportProgress(state: 'playing' | 'paused' | 'stopped', force = false) {
    const v = videoEl;
    const pos = v ? v.currentTime : currentTime;
    const dur =
      v && Number.isFinite(v.duration) && v.duration > 0
        ? v.duration
        : session.duration_ms / 1000;
    if (!Number.isFinite(pos) || dur <= 0) return;

    const now = Date.now();
    if (!force && now - lastReportedWall < 15000) {
      return;
    }
    lastReportedWall = now;
    void api.reportWatch(session.file_id, pos, dur, state).catch(() => {});
  }

  function sendStopOnce() {
    if (stoppedSent) return;
    stoppedSent = true;
    const v = videoEl;
    const pos = v ? v.currentTime : currentTime;
    const dur =
      v && Number.isFinite(v.duration) && v.duration > 0
        ? v.duration
        : session.duration_ms / 1000;
    void api
      .stop({
        sessionId: session.session_id,
        fileId: session.file_id,
        positionSecs: Number.isFinite(pos) ? pos : 0,
        durationSecs: dur > 0 ? dur : undefined,
      })
      .catch(() => {});
  }

  function exitPlayer() {
    if (videoEl) {
      videoEl.pause();
    }
    sendStopOnce();
    onClose();
  }

  function togglePlay() {
    const v = videoEl;
    if (!v) return;
    if (v.paused) {
      void v.play().catch(() => {});
    } else {
      v.pause();
    }
    bumpHud();
  }

  function seekBy(deltaSecs: number) {
    const v = videoEl;
    if (!v) return;
    const max = Number.isFinite(v.duration) ? v.duration : duration;
    v.currentTime = Math.max(0, Math.min(max || 0, v.currentTime + deltaSecs));
    currentTime = v.currentTime;
    reportProgress(v.paused ? 'paused' : 'playing', true);
    bumpHud();
  }

  function seekTo(targetSecs: number) {
    const v = videoEl;
    if (!v) return;
    v.currentTime = Math.max(0, targetSecs);
    currentTime = v.currentTime;
    reportProgress(v.paused ? 'paused' : 'playing', true);
    bumpHud();
  }

  function toggleMute() {
    const v = videoEl;
    if (!v) return;
    v.muted = !v.muted;
    muted = v.muted;
    showStatus(
      muted
        ? translate(lang, 'player.muted')
        : translate(lang, 'player.volume', { pct: Math.round(volume * 100) }),
    );
    bumpHud();
  }

  function adjustVolume(delta: number) {
    const v = videoEl;
    if (!v) return;
    const base = v.muted ? 0 : v.volume;
    const next = Math.max(0, Math.min(1, Math.round((base + delta) * 20) / 20));
    volume = next;
    v.volume = next;
    v.muted = next === 0;
    muted = v.muted;
    showStatus(
      muted
        ? translate(lang, 'player.muted')
        : translate(lang, 'player.volume', { pct: Math.round(next * 100) }),
    );
    bumpHud();
  }

  function cycleSubtitles() {
    syncTracks();
    if (textTracks.length === 0) {
      showStatus(`${translate(lang, 'player.subtitles')}: ${translate(lang, 'player.subtitlesOff')}`);
      bumpHud();
      return;
    }
    const activeIdx = textTracks.findIndex((t) => t.showing);
    if (activeIdx === -1) {
      const target = textTracks[0];
      selectSubtitle(target.index);
      showStatus(`${translate(lang, 'player.subtitles')}: ${target.label}`);
    } else if (activeIdx + 1 < textTracks.length) {
      const target = textTracks[activeIdx + 1];
      selectSubtitle(target.index);
      showStatus(`${translate(lang, 'player.subtitles')}: ${target.label}`);
    } else {
      selectSubtitle(null);
      showStatus(`${translate(lang, 'player.subtitles')}: ${translate(lang, 'player.subtitlesOff')}`);
    }
    bumpHud();
  }

  function cycleAudio() {
    syncTracks();
    if (audioTracks.length === 0) {
      showStatus(`${translate(lang, 'player.audio')}: ${translate(lang, 'player.noTracks')}`);
      bumpHud();
      return;
    }
    const activeIdx = audioTracks.findIndex((t) => t.enabled);
    const nextIdx = activeIdx === -1 ? 0 : (activeIdx + 1) % audioTracks.length;
    const target = audioTracks[nextIdx];
    selectAudio(target.index);
    showStatus(`${translate(lang, 'player.audio')}: ${target.label}`);
    bumpHud();
  }

  function toggleFullscreen() {
    const el = containerEl;
    if (!el) return;
    if (document.fullscreenElement) {
      void document.exitFullscreen().catch(() => {});
    } else if (typeof el.requestFullscreen === 'function') {
      void el.requestFullscreen().catch(() => {});
    }
    bumpHud();
  }

  function selectAudio(index: number) {
    const at = videoEl?.audioTracks;
    if (!at) return;
    for (let i = 0; i < at.length; i++) {
      at[i].enabled = i === index;
    }
    syncTracks();
    activeMenu = 'none';
  }

  function selectSubtitle(index: number | null) {
    const tt = videoEl?.textTracks;
    if (!tt) return;
    for (let i = 0; i < tt.length; i++) {
      if (tt[i].kind === 'subtitles' || tt[i].kind === 'captions') {
        tt[i].mode = index === i ? 'showing' : 'disabled';
      }
    }
    syncTracks();
    activeMenu = 'none';
  }

  function handleLoadedMetadata() {
    const v = videoEl;
    if (!v) return;
    duration = Number.isFinite(v.duration) && v.duration > 0 ? v.duration : session.duration_ms / 1000;
    if (session.resume_ms > 5000 && session.resume_ms / 1000 < duration - 10) {
      v.currentTime = session.resume_ms / 1000;
      currentTime = v.currentTime;
    }
    syncTracks();
    sampleQuality();
    void v.play().catch(() => {});
  }

  function handleTimeUpdate() {
    const v = videoEl;
    if (!v) return;
    currentTime = v.currentTime;
    if (Number.isFinite(v.duration) && v.duration > 0) {
      duration = v.duration;
    }
    if (showStats) {
      sampleQuality();
    }
    if (!v.paused && !v.ended) {
      reportProgress('playing', false);
    }
  }

  function handlePlay() {
    playing = true;
    playError = '';
    bumpHud();
  }

  function handlePause() {
    playing = false;
    reportProgress('paused', true);
    hudVisible = true;
    if (hideHudTimer !== null) {
      window.clearTimeout(hideHudTimer);
      hideHudTimer = null;
    }
  }

  function handleEnded() {
    playing = false;
    reportProgress('stopped', true);
    if (session.next_episode && !upNextDismissed) {
      sendStopOnce();
      onPlayNext(session.next_episode.title_id, session.next_episode.file_id);
    } else {
      hudVisible = true;
    }
  }

  function handleError() {
    playError = translate(lang, 'player.failed');
    hudVisible = true;
  }

  // Up Next countdown runs ONLY during the final 10s when showUpNext is true
  $effect(() => {
    if (!showUpNext || !session.next_episode) {
      upNextSeconds = null;
      return;
    }
    const rem = Math.max(1, Math.ceil(duration - currentTime));
    upNextSeconds = rem;
  });

  // Reset per-session flags when switching episodes inside player
  $effect(() => {
    void session.session_id;
    stoppedSent = false;
    playError = '';
    statusBanner = '';
    upNextDismissed = false;
    lastReportedWall = 0;
  });

  // Keep subtitle & audio track menus synced with both sidecar <track>s and embedded MKV tracks
  $effect(() => {
    const v = videoEl;
    if (!v) return;
    void sidecarSubtitles;
    syncTracks();
    const tt = v.textTracks;
    const at = v.audioTracks;
    const onTrackChange = () => syncTracks();
    tt.addEventListener('addtrack', onTrackChange);
    tt.addEventListener('removetrack', onTrackChange);
    tt.addEventListener('change', onTrackChange);
    at?.addEventListener?.('addtrack', onTrackChange);
    at?.addEventListener?.('removetrack', onTrackChange);
    at?.addEventListener?.('change', onTrackChange);
    return () => {
      tt.removeEventListener('addtrack', onTrackChange);
      tt.removeEventListener('removetrack', onTrackChange);
      tt.removeEventListener('change', onTrackChange);
      at?.removeEventListener?.('addtrack', onTrackChange);
      at?.removeEventListener?.('removetrack', onTrackChange);
      at?.removeEventListener?.('change', onTrackChange);
    };
  });

  // Keyboard shortcuts strictly inside player; cleanup calls POST /api/stop
  $effect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      switch (e.key) {
        case 'Escape':
        case 'Backspace':
          e.preventDefault();
          if (activeMenu !== 'none') {
            activeMenu = 'none';
          } else {
            exitPlayer();
          }
          break;
        case ' ':
        case 'k':
        case 'K':
          e.preventDefault();
          togglePlay();
          break;
        case 'ArrowLeft':
          e.preventDefault();
          seekBy(-10);
          break;
        case 'ArrowRight':
          e.preventDefault();
          seekBy(10);
          break;
        case 'j':
        case 'J':
          e.preventDefault();
          seekBy(-30);
          break;
        case 'l':
        case 'L':
          e.preventDefault();
          seekBy(30);
          break;
        case 'ArrowUp':
          e.preventDefault();
          adjustVolume(0.1);
          break;
        case 'ArrowDown':
          e.preventDefault();
          adjustVolume(-0.1);
          break;
        case 'c':
        case 'C':
          e.preventDefault();
          cycleSubtitles();
          break;
        case 'a':
        case 'A':
          e.preventDefault();
          cycleAudio();
          break;
        case 's':
        case 'S':
          if (activeSkip) {
            e.preventDefault();
            seekTo(activeSkip.win.end_secs);
          }
          break;
        case 'f':
        case 'F':
          e.preventDefault();
          toggleFullscreen();
          break;
        case 'm':
        case 'M':
          e.preventDefault();
          toggleMute();
          break;
        case 'i':
        case 'I':
          e.preventDefault();
          showStats = !showStats;
          if (showStats) sampleQuality();
          break;
      }
    }

    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      if (hideHudTimer !== null) window.clearTimeout(hideHudTimer);
      if (statusBannerTimer !== null) window.clearTimeout(statusBannerTimer);
      sendStopOnce();
    };
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="player-root"
  bind:this={containerEl}
  onmousemove={bumpHud}
  onmousedown={bumpHud}
>
  <!-- svelte-ignore a11y_media_has_caption -->
  <video
    bind:this={videoEl}
    class="video-el"
    src={mediaSrc}
    autoplay
    playsinline
    preload="auto"
    onloadedmetadata={handleLoadedMetadata}
    ontimeupdate={handleTimeUpdate}
    onplay={handlePlay}
    onpause={handlePause}
    onended={handleEnded}
    onerror={handleError}
    onclick={togglePlay}
  >
    {#each sidecarSubtitles as sub (sub.id)}
      <track
        kind="subtitles"
        src={api.subtitleUrl(sub.url)}
        srclang={sub.lang}
        label={sub.label}
      />
    {/each}
  </video>

  {#if statusBanner}
    <div class="status-pill glass-raised" role="status" aria-live="polite">
      {statusBanner}
    </div>
  {/if}

  <!-- Playback diagnostics pill (`I`) -->
  {#if showStats}
    <aside class="stats-hud glass-raised t-tabular" role="status">
      <div class="stats-title">{translate(lang, 'player.statsTitle')}</div>
      <div class="stat-line">
        <span>{translate(lang, 'player.resolution')}</span>
        <strong>{videoWidth} × {videoHeight}</strong>
      </div>
      <div class="stat-line">
        <span>{translate(lang, 'player.frames')}</span>
        <strong>{totalFrames} ({translate(lang, 'player.dropped')}: {droppedFrames})</strong>
      </div>
      <div class="stat-line">
        <span>Time</span>
        <strong>{formatTimecode(currentTime)} / {formatTimecode(duration)}</strong>
      </div>
      <div class="stat-line">
        <span>{translate(lang, 'player.source')}</span>
        <strong>{session.is_stitch_source ? 'Stitch AppSource' : 'HTTP Range'} · {jitless ? 'JITless' : 'JIT'}</strong>
      </div>
    </aside>
  {/if}

  <!-- Skip Intro / Recap / Credits glass pill -->
  {#if activeSkip}
    <button
      type="button"
      class="skip-pill btn btn-primary"
      onclick={() => activeSkip && seekTo(activeSkip.win.end_secs)}
    >
      {translate(
        lang,
        activeSkip.kind === 'intro'
          ? 'player.skipIntro'
          : activeSkip.kind === 'recap'
            ? 'player.skipRecap'
            : 'player.skipCredits',
      )} <span class="kbd-hint">S</span> →
    </button>
  {/if}

  <!-- Up Next ending card -->
  {#if showUpNext && session.next_episode}
    {@const nextEp = session.next_episode}
    <div class="upnext-card glass-raised">
      <span class="t-label t-tabular">
        {translate(lang, 'player.advanceLabel', { seconds: upNextSeconds ?? 0 })}
      </span>
      <strong>{formatEpisodeLabel(nextEp, lang)}</strong>
      <div class="upnext-actions">
        <button
          type="button"
          class="btn btn-primary btn-sm"
          onclick={() => {
            sendStopOnce();
            onPlayNext(nextEp.title_id, nextEp.file_id);
          }}
        >
          ▶ {translate(lang, 'player.advanceNow')}
        </button>
        <button
          type="button"
          class="btn btn-sm"
          onclick={() => (upNextDismissed = true)}
        >
          {translate(lang, 'player.advanceCancel')}
        </button>
      </div>
    </div>
  {/if}

  {#if playError}
    <div class="error-overlay glass-raised">
      <p>{playError}</p>
      <button type="button" class="btn btn-primary" onclick={exitPlayer}>
        {translate(lang, 'player.back')}
      </button>
    </div>
  {/if}

  <!-- Auto-hiding glass transport HUD -->
  <div class="hud" class:hidden={!hudVisible && activeMenu === 'none' && !playError}>
    <div class="hud-top">
      <button type="button" class="btn btn-sm" onclick={exitPlayer}>
        ‹ {translate(lang, 'common.back')}
      </button>

      <div class="hud-top-right">
        <Badges items={badges} />
        <button
          type="button"
          class="chip"
          class:active={showStats}
          onclick={() => {
            showStats = !showStats;
            if (showStats) sampleQuality();
          }}
        >
          I · Stats
        </button>
      </div>
    </div>

    <div class="hud-bottom">
      <div class="title-block">
        {#if session.subtitle}
          <span class="sub-line">{session.subtitle}</span>
        {/if}
        <h1 class="t-title">{session.title}</h1>
      </div>

      <!-- Seek scrubber -->
      <div class="scrub-row">
        <span class="time t-tabular">{formatTimecode(currentTime)}</span>
        <input
          class="scrubber"
          type="range"
          min="0"
          max={duration > 0 ? duration : 1}
          step="0.5"
          value={currentTime}
          aria-label="Seek"
          oninput={(e) => seekTo(Number((e.currentTarget as HTMLInputElement).value))}
        />
        <span class="time t-tabular">-{formatTimecode(Math.max(0, duration - currentTime))}</span>
      </div>

      <!-- Transport & track controls -->
      <div class="controls-row">
        <div class="left-controls">
          <button type="button" class="btn btn-primary" onclick={togglePlay}>
            {playing ? '❚❚' : '▶'}
          </button>
          <button type="button" class="btn btn-sm t-tabular" onclick={() => seekBy(-10)}>
            −10s
          </button>
          <button type="button" class="btn btn-sm t-tabular" onclick={() => seekBy(10)}>
            +10s
          </button>
          <button type="button" class="btn btn-sm" onclick={toggleMute}>
            {muted ? translate(lang, 'player.unmute') : translate(lang, 'player.mute')}
          </button>
          <input
            class="vol-slider"
            type="range"
            min="0"
            max="1"
            step="0.05"
            value={muted ? 0 : volume}
            aria-label="Volume"
            oninput={(e) => {
              const v = Number((e.currentTarget as HTMLInputElement).value);
              volume = v;
              if (videoEl) {
                videoEl.volume = v;
                videoEl.muted = v === 0;
                muted = videoEl.muted;
              }
            }}
          />
        </div>

        <div class="right-controls">
          <div class="menu-anchor">
            <button
              type="button"
              class="chip"
              class:active={activeMenu === 'audio'}
              onclick={() => {
                syncTracks();
                activeMenu = activeMenu === 'audio' ? 'none' : 'audio';
              }}
            >
              {translate(lang, 'player.audio')} <span class="kbd-hint">A</span>
            </button>
            {#if activeMenu === 'audio'}
              <div class="track-menu glass-raised">
                {#if audioTracks.length === 0}
                  <div class="track-empty">{translate(lang, 'player.noTracks')}</div>
                {:else}
                  {#each audioTracks as t (t.index)}
                    <button
                      type="button"
                      class="track-item"
                      class:active={t.enabled}
                      onclick={() => selectAudio(t.index)}
                    >
                      <span>{t.enabled ? '✓ ' : ''}{t.label}</span>
                    </button>
                  {/each}
                {/if}
              </div>
            {/if}
          </div>

          <div class="menu-anchor">
            <button
              type="button"
              class="chip"
              class:active={activeMenu === 'subtitles'}
              onclick={() => {
                syncTracks();
                activeMenu = activeMenu === 'subtitles' ? 'none' : 'subtitles';
              }}
            >
              {translate(lang, 'player.subtitles')} <span class="kbd-hint">C</span>
            </button>
            {#if activeMenu === 'subtitles'}
              <div class="track-menu glass-raised">
                <button
                  type="button"
                  class="track-item"
                  class:active={textTracks.every((t) => !t.showing)}
                  onclick={() => selectSubtitle(null)}
                >
                  {translate(lang, 'player.subtitlesOff')}
                </button>
                {#each textTracks as t (t.index)}
                  <button
                    type="button"
                    class="track-item"
                    class:active={t.showing}
                    onclick={() => selectSubtitle(t.index)}
                  >
                    <span>{t.showing ? '✓ ' : ''}{t.label}</span>
                  </button>
                {/each}
              </div>
            {/if}
          </div>

          <button type="button" class="chip" onclick={toggleFullscreen}>
            {translate(lang, 'player.fullscreen')} <span class="kbd-hint">F</span>
          </button>
        </div>
      </div>

      <div class="shortcut-strip" aria-hidden="true">
        {translate(lang, 'player.shortcuts')}
      </div>
    </div>
  </div>
</div>

<style>
  .player-root {
    position: fixed;
    inset: 0;
    z-index: 100;
    background: #000;
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
  }

  .video-el {
    width: 100%;
    height: 100%;
    object-fit: contain;
    background: #000;
  }

  .hud {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 20px var(--gutter) 28px;
    padding-left: max(var(--gutter), 88px);
    background:
      linear-gradient(to bottom, rgba(11, 11, 15, 0.72) 0%, transparent 24%),
      linear-gradient(to top, rgba(11, 11, 15, 0.9) 0%, rgba(11, 11, 15, 0.48) 28%, transparent 52%);
    opacity: 1;
    transition: opacity var(--dur-overlay-out) var(--ease-calm);
    pointer-events: none;
  }

  .hud.hidden {
    opacity: 0;
  }

  .hud-top,
  .hud-bottom {
    pointer-events: auto;
  }

  .hud.hidden .hud-top,
  .hud.hidden .hud-bottom {
    pointer-events: none;
  }

  .hud-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .hud-top-right {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .hud-bottom {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .title-block h1 {
    margin: 2px 0 0;
  }

  .sub-line {
    font-size: 13.5px;
    color: var(--text-secondary);
  }

  .scrub-row {
    display: grid;
    grid-template-columns: auto 1fr auto;
    align-items: center;
    gap: 14px;
  }

  .time {
    font-size: 13px;
    color: var(--text-secondary);
    min-width: 52px;
  }

  .scrubber,
  .vol-slider {
    accent-color: var(--white);
    cursor: pointer;
  }

  .scrubber {
    width: 100%;
    height: 6px;
  }

  .vol-slider {
    width: 82px;
  }

  .controls-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
  }

  .left-controls,
  .right-controls {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }

  .menu-anchor {
    position: relative;
  }

  .track-menu {
    position: absolute;
    bottom: calc(100% + 10px);
    right: 0;
    min-width: 200px;
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    z-index: 20;
  }

  .track-item {
    padding: 9px 12px;
    border-radius: var(--radius-poster);
    text-align: left;
    font-size: 13.5px;
    color: var(--text);
  }

  .track-item.active {
    background: var(--glass-accented);
    color: var(--white);
  }

  .track-item:hover,
  .track-item:focus-visible {
    outline: none;
    background: var(--white);
    color: var(--on-white);
  }

  .track-empty {
    padding: 8px 12px;
    font-size: 13px;
    color: var(--text-muted);
  }

  .skip-pill {
    position: absolute;
    right: var(--gutter);
    bottom: 146px;
    z-index: 15;
  }

  .upnext-card {
    position: absolute;
    right: var(--gutter);
    bottom: 146px;
    z-index: 16;
    padding: 18px 20px;
    max-width: 340px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .upnext-actions {
    display: flex;
    gap: 8px;
  }

  .stats-hud {
    position: absolute;
    top: 72px;
    right: var(--gutter);
    z-index: 18;
    padding: 14px 16px;
    min-width: 260px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12.5px;
  }

  .stats-title {
    font-weight: 700;
    color: var(--accent);
    margin-bottom: 2px;
  }

  .stat-line {
    display: flex;
    justify-content: space-between;
    gap: 14px;
    color: var(--text-secondary);
  }

  .stat-line strong {
    color: var(--white);
    font-family: var(--font-mono);
    font-size: 12px;
  }

  .error-overlay {
    position: absolute;
    z-index: 25;
    padding: 24px 28px;
    max-width: 420px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 14px;
  }

  .error-overlay p {
    margin: 0;
    color: var(--text);
  }

  .status-pill {
    position: absolute;
    top: 72px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 19;
    padding: 8px 16px;
    border-radius: 999px;
    font-size: 13px;
    font-weight: 500;
    color: var(--white);
    pointer-events: none;
  }

  .kbd-hint {
    opacity: 0.62;
    font-size: 11px;
    font-weight: 600;
    margin-left: 4px;
    letter-spacing: 0.02em;
  }

  .shortcut-strip {
    font-size: 11.5px;
    color: var(--text-muted);
    opacity: 0.78;
    letter-spacing: 0.01em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
