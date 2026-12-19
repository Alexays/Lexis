<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatEpisodeLabel, formatTimecode, mediaBadges } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import {
    PLAYBACK_SPEEDS,
    SUBTITLE_OFFSET_STEP,
    ZOOM_MODES,
    applyCueTimingOffset,
    clampSubtitleOffset,
    computeBufferedAhead,
    findAdjacentChapter,
    findCurrentChapterIndex,
    formatSubtitleOffset,
    loadPlayerPrefs,
    matchPreferredTrack,
    normalizeLangCode,
    savePlayerPrefs,
    type CueLike,
    type SubtitleSize,
    type SubtitleStyle,
    type ZoomMode,
  } from '../lib/prefs.ts';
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

  const initialPrefs = loadPlayerPrefs();

  let videoEl = $state<VideoWithTracks | null>(null);
  let containerEl = $state<HTMLDivElement | null>(null);

  let playing = $state(false);
  let currentTime = $state(0);
  let duration = $state(0);
  let muted = $state(false);
  let volume = $state(1);
  let hudVisible = $state(true);
  let showStats = $state(false);
  let activeMenu = $state<'none' | 'audio' | 'subtitles' | 'chapters' | 'playback'>('none');
  let playError = $state('');
  let statusBanner = $state('');

  let subtitleSize = $state<SubtitleSize>(initialPrefs.subtitleSize);
  let subtitleStyle = $state<SubtitleStyle>(initialPrefs.subtitleStyle);
  let zoomMode = $state<ZoomMode>(initialPrefs.zoomMode);
  let playbackSpeed = $state(initialPrefs.playbackSpeed);
  let preferredAudioLang = $derived(session.preferred_audio_lang ?? '');
  let preferredSubtitleLang = $derived(session.preferred_subtitle_lang ?? '');

  let subtitleOffset = $state(0);
  const cueOriginals = new WeakMap<CueLike, CueLike>();

  // Track snapshots synced from HTMLVideoElement events
  let audioTracks = $state<{ index: number; label: string; language: string; enabled: boolean }[]>([]);
  let textTracks = $state<{ index: number; label: string; language: string; showing: boolean }[]>([]);

  // Sampled only while the stats HUD is open.
  let totalFrames = $state(0);
  let droppedFrames = $state(0);
  let videoWidth = $state(0);
  let videoHeight = $state(0);
  let bufferAheadSecs = $state(0);
  let streamBytes = $state(0);
  let streamMBps = $state<number | null>(null);

  // Up Next countdown state
  let upNextDismissed = $state(false);
  let upNextSeconds = $state<number | null>(null);

  let hideHudTimer: number | null = null;
  let statusBannerTimer: number | null = null;
  let lastReportedWall = 0;
  let stoppedSent = false;
  let autoAudioApplied = false;
  let autoSubApplied = false;

  let mediaSrc = $derived(api.mediaUrl(session));
  let sidecarSubtitles = $derived(session.subtitles ?? []);
  let chapters = $derived(session.chapters ?? []);
  let badges = $derived(mediaBadges(session.media));

  let currentChapterIndex = $derived(findCurrentChapterIndex(chapters, currentTime));
  let currentChapter = $derived(
    currentChapterIndex >= 0 ? (chapters[currentChapterIndex] ?? null) : null,
  );

  let activeAudioLabel = $derived(
    audioTracks.find((t) => t.enabled)?.label ?? translate(lang, 'player.noTracks'),
  );
  let activeSubtitleLabel = $derived(
    textTracks.find((t) => t.showing)?.label ?? translate(lang, 'player.subtitlesOff'),
  );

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

  function zoomLabel(mode: ZoomMode): string {
    switch (mode) {
      case 'fit':
        return translate(lang, 'player.zoomFit');
      case 'fill':
        return translate(lang, 'player.zoomFill');
      case 'stretch':
        return translate(lang, 'player.zoomStretch');
    }
  }

  function formatSpeed(speed: number): string {
    return Number.isInteger(speed) ? `${speed}.0` : String(speed);
  }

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

  function applyOffsetToTextTracks() {
    const v = videoEl;
    if (!v) return;
    const tt = v.textTracks;
    for (let i = 0; i < tt.length; i++) {
      const track = tt[i];
      if (track.kind === 'subtitles' || track.kind === 'captions') {
        applyCueTimingOffset(track.cues as ArrayLike<CueLike> | null, subtitleOffset, cueOriginals);
      }
    }
  }

  function tryApplyPreferredTracks() {
    const v = videoEl;
    if (!v) return;

    if (!autoAudioApplied && preferredAudioLang && audioTracks.length > 0 && v.audioTracks) {
      const match = matchPreferredTrack(audioTracks, preferredAudioLang);
      if (match !== -1) {
        const target = audioTracks[match];
        for (let i = 0; i < v.audioTracks.length; i++) {
          v.audioTracks[i].enabled = i === target.index;
        }
        autoAudioApplied = true;
      }
    }

    if (!autoSubApplied && preferredSubtitleLang && textTracks.length > 0) {
      if (preferredSubtitleLang === 'off') {
        for (let i = 0; i < v.textTracks.length; i++) {
          const tr = v.textTracks[i];
          if (tr.kind === 'subtitles' || tr.kind === 'captions') {
            tr.mode = 'disabled';
          }
        }
        autoSubApplied = true;
      } else {
        const match = matchPreferredTrack(textTracks, preferredSubtitleLang);
        if (match !== -1) {
          const target = textTracks[match];
          for (let i = 0; i < v.textTracks.length; i++) {
            const tr = v.textTracks[i];
            if (tr.kind === 'subtitles' || tr.kind === 'captions') {
              tr.mode = i === target.index ? 'showing' : 'disabled';
            }
          }
          autoSubApplied = true;
        }
      }
    }
  }

  function syncTracks() {
    const v = videoEl;
    if (!v) return;
    const at = v.audioTracks;
    if (at && at.length > 0) {
      const list: { index: number; label: string; language: string; enabled: boolean }[] = [];
      for (let i = 0; i < at.length; i++) {
        const track = at[i];
        list.push({
          index: i,
          label: track.label || track.language || `Track ${i + 1}`,
          language: track.language || '',
          enabled: track.enabled,
        });
      }
      audioTracks = list;
    } else {
      audioTracks = [];
    }

    const tt = v.textTracks;
    const subs: { index: number; label: string; language: string; showing: boolean }[] = [];
    for (let i = 0; i < tt.length; i++) {
      const track = tt[i];
      if (track.kind === 'subtitles' || track.kind === 'captions') {
        subs.push({
          index: i,
          label: track.label || track.language || `Subtitles ${i + 1}`,
          language: track.language || '',
          showing: track.mode === 'showing',
        });
      }
    }
    textTracks = subs;

    const beforeAudio = autoAudioApplied;
    const beforeSub = autoSubApplied;
    tryApplyPreferredTracks();
    if (autoAudioApplied !== beforeAudio || autoSubApplied !== beforeSub) {
      // Refresh reflected enabled/showing flags once without looping.
      if (at && at.length > 0) {
        audioTracks = audioTracks.map((item) => ({
          ...item,
          enabled: at[item.index]?.enabled ?? item.enabled,
        }));
      }
      textTracks = textTracks.map((item) => ({
        ...item,
        showing: tt[item.index]?.mode === 'showing',
      }));
    }

    if (subtitleOffset !== 0) {
      applyOffsetToTextTracks();
    }
  }

  function sampleQuality() {
    const v = videoEl;
    if (!v) return;
    videoWidth = v.videoWidth;
    videoHeight = v.videoHeight;
    bufferAheadSecs = computeBufferedAhead(v.buffered, v.currentTime);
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

  function jumpChapter(direction: 'prev' | 'next') {
    if (chapters.length === 0) return;
    const target = findAdjacentChapter(chapters, currentTime, direction);
    if (!target) return;
    seekTo(target.start_ms / 1000);
    showStatus(`${translate(lang, 'player.chapterLabel')}: ${target.title}`);
  }

  function nudgeSubtitleOffset(delta: number) {
    subtitleOffset = clampSubtitleOffset(subtitleOffset + delta);
    applyOffsetToTextTracks();
    showStatus(
      translate(lang, 'player.subtitleSyncToast', {
        offset: formatSubtitleOffset(subtitleOffset),
      }),
    );
    bumpHud();
  }

  function resetSubtitleOffset() {
    subtitleOffset = 0;
    applyOffsetToTextTracks();
    showStatus(
      translate(lang, 'player.subtitleSyncToast', {
        offset: formatSubtitleOffset(0),
      }),
    );
    bumpHud();
  }

  function persistPrefs() {
    savePlayerPrefs({ subtitleSize, subtitleStyle, zoomMode, playbackSpeed });
    bumpHud();
  }

  function setPlaybackSpeed(speed: number) {
    playbackSpeed = speed;
    if (videoEl) {
      videoEl.playbackRate = speed;
    }
    showStatus(translate(lang, 'player.speedToast', { speed: formatSpeed(speed) }));
    persistPrefs();
  }

  function setZoomMode(mode: ZoomMode) {
    zoomMode = mode;
    showStatus(translate(lang, 'player.zoomToast', { mode: zoomLabel(mode) }));
    persistPrefs();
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
    autoAudioApplied = true;
    let chosenLang = '';
    for (let i = 0; i < at.length; i++) {
      at[i].enabled = i === index;
      if (i === index) {
        chosenLang = normalizeLangCode(at[i].language || at[i].label);
      }
    }
    if (chosenLang) {
      void api.patchPrefs({ preferred_audio_lang: chosenLang }).catch(() => {});
    }
    syncTracks();
    activeMenu = 'none';
  }

  function selectSubtitle(index: number | null) {
    const tt = videoEl?.textTracks;
    if (!tt) return;
    autoSubApplied = true;
    let chosenLang = 'off';
    for (let i = 0; i < tt.length; i++) {
      if (tt[i].kind === 'subtitles' || tt[i].kind === 'captions') {
        const enable = index === i;
        tt[i].mode = enable ? 'showing' : 'disabled';
        if (enable) {
          chosenLang = normalizeLangCode(tt[i].language || tt[i].label) || tt[i].label;
          if (subtitleOffset !== 0) {
            applyCueTimingOffset(tt[i].cues as ArrayLike<CueLike> | null, subtitleOffset, cueOriginals);
          }
        }
      }
    }
    void api
      .patchPrefs({
        subtitles_enabled: chosenLang !== 'off',
        preferred_subtitle_lang: chosenLang,
      })
      .catch(() => {});
    syncTracks();
  }

  function handleTrackLoad() {
    syncTracks();
    if (subtitleOffset !== 0) {
      applyOffsetToTextTracks();
    }
  }

  function handleLoadedMetadata() {
    const v = videoEl;
    if (!v) return;
    duration = Number.isFinite(v.duration) && v.duration > 0 ? v.duration : session.duration_ms / 1000;
    v.playbackRate = playbackSpeed;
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
    if (videoEl) {
      videoEl.playbackRate = playbackSpeed;
    }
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
    autoAudioApplied = false;
    autoSubApplied = false;
    subtitleOffset = 0;
    playError = '';
    statusBanner = '';
    upNextDismissed = false;
    lastReportedWall = 0;
  });

  // Samples the bytes served once a second, only while the stats HUD is open.
  $effect(() => {
    if (!showStats) return;
    const sid = session.session_id;
    let cancelled = false;
    let last: { bytes: number; at: number } | null = null;
    streamMBps = null;
    const poll = () => {
      sampleQuality();
      void api
        .playStats(sid)
        .then(({ bytes_read }) => {
          if (cancelled) return;
          const at = performance.now();
          if (last && at > last.at) {
            streamMBps = (bytes_read - last.bytes) / 1000 / (at - last.at);
          }
          last = { bytes: bytes_read, at };
          streamBytes = bytes_read;
        })
        .catch(() => {});
    };
    poll();
    const timer = window.setInterval(poll, 1000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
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
        case '[':
          if (chapters.length > 0) {
            e.preventDefault();
            jumpChapter('prev');
          }
          break;
        case ']':
          if (chapters.length > 0) {
            e.preventDefault();
            jumpChapter('next');
          }
          break;
        case 'g':
        case 'G':
          e.preventDefault();
          nudgeSubtitleOffset(-SUBTITLE_OFFSET_STEP);
          break;
        case 'h':
        case 'H':
          e.preventDefault();
          nudgeSubtitleOffset(SUBTITLE_OFFSET_STEP);
          break;
        case 'z':
        case 'Z':
          e.preventDefault();
          setZoomMode(ZOOM_MODES[(ZOOM_MODES.indexOf(zoomMode) + 1) % ZOOM_MODES.length]);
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
  let played = $derived(duration > 0 ? Math.min(1, currentTime / duration) : 0);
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
    class={`video-el zoom-${zoomMode} sub-size-${subtitleSize} sub-style-${subtitleStyle}`}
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
        onload={handleTrackLoad}
      />
    {/each}
  </video>

  {#if statusBanner}
    <div class="status-pill glass-raised" role="status" aria-live="polite">
      {statusBanner}
    </div>
  {/if}

  <!-- Upgraded Geek Diagnostics HUD (`I`) -->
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
        <span>{translate(lang, 'player.buffer')}</span>
        <strong>{bufferAheadSecs.toFixed(1)}s</strong>
      </div>
      <div class="stat-line">
        <span>{translate(lang, 'player.throughput')}</span>
        <strong>
          {streamMBps === null ? '-' : `${streamMBps.toFixed(1)} MB/s`} · {(streamBytes / 1e6).toFixed(0)} MB
        </strong>
      </div>
      {#if currentChapter}
        <div class="stat-line">
          <span>{translate(lang, 'player.chapterLabel')}</span>
          <strong class="stat-clip">{currentChapter.title}</strong>
        </div>
      {/if}
      <div class="stat-line">
        <span>{translate(lang, 'player.audio')}</span>
        <strong class="stat-clip">{activeAudioLabel}</strong>
      </div>
      <div class="stat-line">
        <span>{translate(lang, 'player.subtitles')}</span>
        <strong class="stat-clip">{activeSubtitleLabel}</strong>
      </div>
      <div class="stat-line">
        <span>{translate(lang, 'player.playback')}</span>
        <strong>{formatSpeed(playbackSpeed)}x · {zoomLabel(zoomMode)}</strong>
      </div>
      <div class="stat-line">
        <span>{translate(lang, 'player.offset')}</span>
        <strong>{formatSubtitleOffset(subtitleOffset)}</strong>
      </div>
      <div class="stat-line">
        <span>{translate(lang, 'player.time')}</span>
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
      )} <span class="kbd-hint">S</span>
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

      <!-- the bar across the screen, the time played under its needle and the time left at its end -->
      <div class="scrub-block" style:--played={played}>
        <div class="scrubber-wrap">
          {#if chapters.length > 0 && duration > 0}
            <div class="chapter-ticks" aria-hidden="true">
              {#each chapters as ch, idx (idx)}
                {@const pct = (ch.start_ms / 1000 / duration) * 100}
                {#if pct > 0.5 && pct < 99.5}
                  <span class="chapter-tick" style:left={`${pct}%`}></span>
                {/if}
              {/each}
            </div>
          {/if}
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
        </div>
        <div class="times t-tabular">
          <span class="time-now">
            {formatTimecode(currentTime)}
            {#if currentChapter}<span class="chapter-now">{currentChapter.title}</span>{/if}
          </span>
          <span class="time-end">-{formatTimecode(Math.max(0, duration - currentTime))}</span>
        </div>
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
          {#if chapters.length > 0}
            <div class="menu-anchor">
              <button
                type="button"
                class="chip"
                class:active={activeMenu === 'chapters'}
                onclick={() => {
                  activeMenu = activeMenu === 'chapters' ? 'none' : 'chapters';
                }}
              >
                {translate(lang, 'player.chapters')} <span class="kbd-hint">[ ]</span>
              </button>
              {#if activeMenu === 'chapters'}
                <div class="track-menu chapters-menu glass-raised">
                  {#each chapters as ch, idx (idx)}
                    <button
                      type="button"
                      class="track-item chapter-item"
                      class:active={idx === currentChapterIndex}
                      onclick={() => {
                        seekTo(ch.start_ms / 1000);
                        activeMenu = 'none';
                      }}
                    >
                      <span class="chapter-title">
                        {idx === currentChapterIndex ? '✓ ' : ''}{ch.title}
                      </span>
                      <span class="chapter-time t-tabular">
                        {formatTimecode(ch.start_ms / 1000)}
                      </span>
                    </button>
                  {/each}
                </div>
              {/if}
            </div>
          {/if}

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
              <div class="track-menu subtitles-menu glass-raised">
                <div class="menu-section">
                  <button
                    type="button"
                    class="track-item"
                    class:active={textTracks.every((t) => !t.showing)}
                    onclick={() => selectSubtitle(null)}
                  >
                    {textTracks.every((t) => !t.showing) ? '✓ ' : ''}{translate(lang, 'player.subtitlesOff')}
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

                <div class="menu-divider"></div>

                <!-- Live Subtitle Timing Offset (-10.0s .. +10.0s, step 0.1s) -->
                <div class="menu-control-group">
                  <div class="menu-label-row">
                    <span class="t-label">{translate(lang, 'player.subtitleSync')}</span>
                    <span class="offset-readout t-tabular">{formatSubtitleOffset(subtitleOffset)}</span>
                  </div>
                  <div class="segmented-row">
                    <button
                      type="button"
                      class="seg-btn t-tabular"
                      onclick={() => nudgeSubtitleOffset(-SUBTITLE_OFFSET_STEP)}
                    >
                      −0.1s <span class="kbd-hint">G</span>
                    </button>
                    <button
                      type="button"
                      class="seg-btn"
                      disabled={subtitleOffset === 0}
                      onclick={resetSubtitleOffset}
                    >
                      {translate(lang, 'player.reset')}
                    </button>
                    <button
                      type="button"
                      class="seg-btn t-tabular"
                      onclick={() => nudgeSubtitleOffset(SUBTITLE_OFFSET_STEP)}
                    >
                      +0.1s <span class="kbd-hint">H</span>
                    </button>
                  </div>
                </div>

                <!-- Subtitle Appearance: Size & Style -->
                <div class="menu-control-group">
                  <span class="t-label">{translate(lang, 'player.subtitleSize')}</span>
                  <div class="segmented-row">
                    {#each (['small', 'medium', 'large'] as const) as sz (sz)}
                      <button
                        type="button"
                        class="seg-btn"
                        class:active={subtitleSize === sz}
                        onclick={() => {
                          subtitleSize = sz;
                          persistPrefs();
                        }}
                      >
                        {translate(
                          lang,
                          sz === 'small'
                            ? 'player.sizeSmall'
                            : sz === 'medium'
                              ? 'player.sizeMedium'
                              : 'player.sizeLarge',
                        )}
                      </button>
                    {/each}
                  </div>
                </div>

                <div class="menu-control-group">
                  <span class="t-label">{translate(lang, 'player.subtitleStyle')}</span>
                  <div class="segmented-row">
                    {#each (['outline', 'scrim', 'glass'] as const) as st (st)}
                      <button
                        type="button"
                        class="seg-btn"
                        class:active={subtitleStyle === st}
                        onclick={() => {
                          subtitleStyle = st;
                          persistPrefs();
                        }}
                      >
                        {translate(
                          lang,
                          st === 'outline'
                            ? 'player.styleOutline'
                            : st === 'scrim'
                              ? 'player.styleScrim'
                              : 'player.styleGlass',
                        )}
                      </button>
                    {/each}
                  </div>
                </div>
              </div>
            {/if}
          </div>

          <div class="menu-anchor">
            <button
              type="button"
              class="chip t-tabular"
              class:active={activeMenu === 'playback' || playbackSpeed !== 1 || zoomMode !== 'fit'}
              onclick={() => {
                activeMenu = activeMenu === 'playback' ? 'none' : 'playback';
              }}
            >
              {formatSpeed(playbackSpeed)}x · {zoomLabel(zoomMode)} <span class="kbd-hint">Z</span>
            </button>
            {#if activeMenu === 'playback'}
              <div class="track-menu playback-menu glass-raised">
                <div class="menu-control-group">
                  <span class="t-label">{translate(lang, 'player.speed')}</span>
                  <div class="speed-grid">
                    {#each PLAYBACK_SPEEDS as sp (sp)}
                      <button
                        type="button"
                        class="seg-btn t-tabular"
                        class:active={playbackSpeed === sp}
                        onclick={() => setPlaybackSpeed(sp)}
                      >
                        {formatSpeed(sp)}x
                      </button>
                    {/each}
                  </div>
                </div>

                <div class="menu-divider"></div>

                <div class="menu-control-group">
                  <span class="t-label">{translate(lang, 'player.zoom')}</span>
                  <div class="segmented-row">
                    {#each (['fit', 'fill', 'stretch'] as const) as zm (zm)}
                      <button
                        type="button"
                        class="seg-btn"
                        class:active={zoomMode === zm}
                        onclick={() => setZoomMode(zm)}
                      >
                        {zoomLabel(zm)}
                      </button>
                    {/each}
                  </div>
                </div>
              </div>
            {/if}
          </div>

          <button type="button" class="chip" onclick={toggleFullscreen}>
            {translate(lang, 'player.fullscreen')} <span class="kbd-hint">F</span>
          </button>
        </div>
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
    --cue-size: 1.05em;
    --cue-bg: transparent;
    --cue-shadow:
      0 2px 6px rgba(0, 0, 0, 0.95),
      0 0 2px rgba(0, 0, 0, 0.98);
  }

  .video-el.zoom-fit {
    object-fit: contain;
  }

  .video-el.zoom-fill {
    object-fit: cover;
  }

  .video-el.zoom-stretch {
    object-fit: fill;
  }

  .video-el.sub-size-small {
    --cue-size: 0.85em;
  }

  .video-el.sub-size-medium {
    --cue-size: 1.05em;
  }

  .video-el.sub-size-large {
    --cue-size: 1.32em;
  }

  .video-el.sub-style-outline {
    --cue-bg: transparent;
    --cue-shadow:
      0 2px 6px rgba(0, 0, 0, 0.96),
      1px 1px 0 rgba(0, 0, 0, 0.92),
      -1px -1px 0 rgba(0, 0, 0, 0.92),
      1px -1px 0 rgba(0, 0, 0, 0.92),
      -1px 1px 0 rgba(0, 0, 0, 0.92);
  }

  .video-el.sub-style-scrim {
    --cue-bg: rgba(11, 11, 15, 0.78);
    --cue-shadow: 0 1px 3px rgba(0, 0, 0, 0.7);
  }

  .video-el.sub-style-glass {
    --cue-bg: rgba(24, 24, 34, 0.56);
    --cue-shadow: 0 2px 10px rgba(0, 0, 0, 0.85);
  }

  .video-el::cue {
    font-family: var(--font-text);
    font-size: var(--cue-size);
    font-weight: 600;
    line-height: 1.35;
    color: var(--white);
    background-color: var(--cue-bg);
    text-shadow: var(--cue-shadow);
  }

  .hud {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: var(--s40) var(--gutter) 44px;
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
    gap: var(--s16);
  }

  .title-block h1 {
    margin: 0 0 var(--s24);
    font-size: 57px;
    font-weight: 700;
    letter-spacing: 0;
  }

  .sub-line {
    font-size: var(--type-caption);
    color: var(--text-secondary);
  }

  .scrub-block {
    display: flex;
    flex-direction: column;
    gap: var(--s8);
  }

  .scrubber-wrap {
    position: relative;
    height: 10px;
  }

  .chapter-ticks {
    position: absolute;
    inset: 0;
    pointer-events: none;
    z-index: 2;
  }

  .chapter-tick {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 3px;
    translate: -1.5px 0;
    background: rgba(11, 11, 15, 0.6);
  }

  /* the played part white over a translucent track, the needle a white tick at its end */
  .scrubber {
    appearance: none;
    position: absolute;
    inset: 0;
    width: 100%;
    height: 10px;
    margin: 0;
    border-radius: 5px;
    background: linear-gradient(
      to right,
      var(--white) calc(var(--played) * 100%),
      rgba(244, 241, 250, 0.35) calc(var(--played) * 100%)
    );
    cursor: pointer;
    outline: none;
  }

  .scrubber::-webkit-slider-thumb {
    appearance: none;
    width: 3px;
    height: 22px;
    border-radius: 1.5px;
    background: var(--white);
  }

  .scrubber:focus-visible::-webkit-slider-thumb {
    width: 6px;
    height: 30px;
  }

  .times {
    position: relative;
    height: 36px;
    font-size: var(--type-caption);
    font-weight: 600;
    color: var(--white);
  }

  /* under the needle, kept inside the bar's ends */
  .time-now {
    position: absolute;
    left: clamp(0px, calc(var(--played) * 100% - 1.2em), calc(100% - 12em));
    display: flex;
    gap: var(--s16);
    white-space: nowrap;
  }

  .time-end {
    position: absolute;
    right: 0;
  }

  .chapter-now {
    max-width: 8em;
    font-weight: 400;
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .vol-slider {
    width: 82px;
    accent-color: var(--white);
    cursor: pointer;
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
    min-width: 210px;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    z-index: 20;
  }

  .chapters-menu {
    min-width: 270px;
    max-width: 340px;
    max-height: 290px;
    overflow-y: auto;
  }

  .subtitles-menu {
    min-width: 272px;
  }

  .playback-menu {
    min-width: 268px;
  }

  .menu-section {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 160px;
    overflow-y: auto;
  }

  .menu-divider {
    height: 1px;
    background: var(--glass-rule);
    margin: 4px 2px;
  }

  .menu-control-group {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 2px;
  }

  .menu-label-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .offset-readout {
    font-size: 12px;
    font-family: var(--font-mono);
    color: var(--white);
  }

  .segmented-row {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
  }

  .speed-grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
  }

  .seg-btn {
    padding: 7px 8px;
    border-radius: var(--radius-poster);
    font-size: 12.5px;
    font-weight: 500;
    text-align: center;
    color: var(--text-secondary);
    background: rgba(11, 11, 15, 0.42);
    border: 1px solid var(--glass-rule);
    transition:
      background-color var(--dur-focus) var(--ease-calm),
      color var(--dur-focus) var(--ease-calm),
      border-color var(--dur-focus) var(--ease-calm);
  }

  .seg-btn.active {
    background: var(--glass-accented);
    border-color: rgba(182, 156, 255, 0.5);
    color: var(--white);
  }

  .seg-btn:hover,
  .seg-btn:focus-visible {
    outline: none;
    background: var(--white);
    color: var(--on-white);
    border-color: var(--white);
  }

  .seg-btn:disabled {
    opacity: 0.38;
    pointer-events: none;
  }

  .track-item {
    padding: 9px 12px;
    border-radius: var(--radius-poster);
    text-align: left;
    font-size: 13.5px;
    color: var(--text);
  }

  .chapter-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .chapter-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .chapter-time {
    font-size: 12px;
    color: var(--text-muted);
    flex-shrink: 0;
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

  .track-item:hover .chapter-time,
  .track-item:focus-visible .chapter-time {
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
    min-width: 290px;
    max-width: 360px;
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
    align-items: baseline;
    gap: 14px;
    color: var(--text-secondary);
  }

  .stat-line strong {
    color: var(--white);
    font-family: var(--font-mono);
    font-size: 12px;
    text-align: right;
  }

  .stat-clip {
    max-width: 190px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
</style>
