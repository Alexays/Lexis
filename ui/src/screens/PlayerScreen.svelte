<script lang="ts">
  import { api } from '../lib/api.ts';
  import { chapterFrames } from '../lib/chapterFrames.ts';
  import { moveSpatialFocus, type Direction } from '../lib/focus.ts';
  import { formatDuration, formatEpisodeLabel, formatTimecode, mediaBadges } from '../lib/format.ts';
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
  import type { ApiVerdict, Lang, PlayResponse, SkipWindow, TitleDetail, TitleItem } from '../lib/types.ts';
  import { tick } from 'svelte';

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
    /** A new session for the same file, from this position (ms): a failed one may be dead. */
    onRetry: (atMs: number | undefined) => void;
    /** Handed the stop's answer, whose ticket is the count the taste it kicked lands at. */
    onClose: (stopped: Promise<{ ticket?: number }>) => void;
  }

  let { lang, session, jitless, onPlayNext, onRetry, onClose }: Props = $props();

  const initialPrefs = loadPlayerPrefs();

  let videoEl = $state<VideoWithTracks | null>(null);
  let containerEl = $state<HTMLDivElement | null>(null);

  let playing = $state(false);
  // a pause the viewer made, marked beside the time played as tvOS does; not a film still loading or ended
  let paused = $state(false);
  let currentTime = $state(0);
  let duration = $state(0);
  let muted = $state(false);
  let volume = $state(1);
  let hudVisible = $state(true);
  // tvOS's remote on a playing film: a press skips 10 s, a hold scans faster every 8 ticks of 250 ms; a run lands as
  // one seek once the presses settle. The mark beside the time says which (speed 0 a skip); from a hidden overlay
  // the bar comes alone.
  const SCAN_STEPS = [15, 30, 60];
  let scrub = $state<number | null>(null);
  let mark = $state<{ back: boolean; speed: number } | null>(null);
  let barOnly = $state(false);
  // tvOS's question over the credits: the verdict on a film nobody judged, then the proposal for after it.
  // Asked once: as a film's credits begin, else at the end of a file with no next episode.
  let asking = $state<'verdict' | TitleItem | null>(null);
  let asked = false;
  const THUMB = 'M3 10h3.5v10H3zM8.5 20h8.3a2 2 0 0 0 2-1.6l1.4-6.6a2 2 0 0 0-2-2.4H14l.7-3.6a1.9 1.9 0 0 0-3.4-1.4L8.5 9.6z';
  const VERDICTS = [
    ['loved', 'detail.love', 'M12 20.5s-8-4.9-8-10.6C4 6.9 6.2 5 8.6 5c1.5 0 2.7.8 3.4 1.9C12.7 5.8 13.9 5 15.4 5 17.8 5 20 6.9 20 9.9c0 5.7-8 10.6-8 10.6z'],
    ['up', 'detail.like', THUMB],
    ['down', 'detail.dislike', THUMB],
  ] as const;
  let ended = false;
  let askEl = $state<HTMLDivElement | null>(null);
  let settleTimer: number | null = null;
  let holdTimer: number | null = null;
  type Tab ='info' | 'chapters' | 'picture' | 'stats';
  const TAB_KEYS: Record<Tab, string> = {
    info: 'player.info',
    chapters: 'player.tabChapters',
    picture: 'player.tabPicture',
    stats: 'player.tabStats',
  };
  const SUB_SIZES = [
    ['small', 'player.sizeSmall'],
    ['medium', 'player.sizeMedium'],
    ['large', 'player.sizeLarge'],
  ] as const;
  const SUB_STYLES = [
    ['outline', 'player.styleOutline'],
    ['scrim', 'player.styleScrim'],
    ['glass', 'player.styleGlass'],
  ] as const;
  // the tab open under the bar, or the track popover open over the round buttons
  let layer = $state<'none' | Tab | 'audio' | 'subtitles'>('none');
  let barEl = $state<HTMLInputElement | null>(null);
  let menuEl = $state<HTMLDivElement | null>(null);
  let detail = $state<TitleDetail | null>(null);
  let fullscreen = $state(false);
  // minutes until the film pauses; 0 off, -1 at the end of this film
  const SLEEP_CHOICES = [0, 15, 30, 45, 60, 90, -1];
  let sleep = $state(0);
  let sleepTimer: number | null = null;
  let playError = $state('');
  let playErrorDetail = $state('');
  let failEl = $state<HTMLDivElement | null>(null);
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
  let chapterFrameUrls = $state<(string | null)[]>([]);
  let chaptersEl = $state<HTMLElement>();
  let badges = $derived(mediaBadges(session.media).slice(0, 2));
  let tabs = $derived<Tab[]>(chapters.length > 0 ? ['info', 'chapters', 'picture', 'stats'] : ['info', 'picture', 'stats']);
  let tabOpen = $derived(layer !== 'none' && layer !== 'audio' && layer !== 'subtitles');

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
      sleep !== -1 &&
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
    if (playing && layer === 'none' && !asking) {
      hideHudTimer = window.setTimeout(() => {
        hudVisible = false;
        hideHudTimer = null;
        barOnly = false;
        if (holdTimer === null) mark = null;
      }, 3200);
    }
  }

  // one press of left or right on a playing film; a paused film moves at once
  function tap(back: boolean) {
    if (holdTimer !== null) return;
    if (!playing) return seekBy(back ? -10 : 10);
    if (!hudVisible) barOnly = true;
    bumpHud();
    mark = { back, speed: 0 };
    moveScrub(back ? -10 : 10);
    if (settleTimer !== null) window.clearTimeout(settleTimer);
    settleTimer = window.setTimeout(commitScrub, 300);
  }

  function hold(back: boolean) {
    if (holdTimer !== null) return;
    if (settleTimer !== null) window.clearTimeout(settleTimer);
    settleTimer = null;
    let ticks = 0;
    const tick = () => {
      const rung = Math.min(Math.floor(ticks++ / 8), SCAN_STEPS.length - 1);
      mark = { back, speed: rung + 2 };
      moveScrub(back ? -SCAN_STEPS[rung] : SCAN_STEPS[rung]);
      bumpHud();
    };
    tick();
    holdTimer = window.setInterval(tick, 250);
  }

  function release() {
    if (holdTimer === null) return;
    window.clearInterval(holdTimer);
    holdTimer = null;
    mark = null;
    commitScrub();
  }

  function moveScrub(delta: number) {
    const max = Number.isFinite(videoEl?.duration) ? (videoEl?.duration ?? 0) : duration;
    scrub = Math.max(0, Math.min(max, (scrub ?? currentTime) + delta));
  }

  function commitScrub() {
    settleTimer = null;
    if (scrub === null) return;
    const at = scrub;
    scrub = null;
    seekTo(at);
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
    // a stream that never opened reached no position: the host keeps the one it has
    if (!v || v.readyState < 1) return;
    const pos = v.currentTime;
    const dur = Number.isFinite(v.duration) && v.duration > 0 ? v.duration : session.duration_ms / 1000;
    if (!Number.isFinite(pos) || dur <= 0) return;

    const now = Date.now();
    if (!force && now - lastReportedWall < 15000) {
      return;
    }
    lastReportedWall = now;
    void api.reportWatch(session.file_id, pos, dur, state).catch(() => {});
  }

  function sendStopOnce(): Promise<{ ticket?: number }> {
    if (stoppedSent) return Promise.resolve({});
    stoppedSent = true;
    const v = videoEl;
    const pos = v && v.readyState >= 1 ? v.currentTime : NaN;
    const dur =
      v && Number.isFinite(v.duration) && v.duration > 0
        ? v.duration
        : session.duration_ms / 1000;
    return api
      .stop({
        sessionId: session.session_id,
        fileId: session.file_id,
        positionSecs: Number.isFinite(pos) ? pos : undefined,
        durationSecs: dur > 0 ? dur : undefined,
      })
      .catch(() => ({}));
  }

  function exitPlayer() {
    if (videoEl) {
      videoEl.pause();
    }
    onClose(sendStopOnce());
  }

  function togglePlay() {
    if (playError) return;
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
    closeLayer();
  }

  /** Back to the bar, the tab or popover closed. */
  function closeLayer() {
    layer = 'none';
    barEl?.focus();
    bumpHud();
  }

  // the open tab follows the focus: a pill opens its own, the bar or a round button closes it
  function followFocus(e: FocusEvent) {
    const el = e.target as HTMLElement;
    const tab = el.dataset.tab as Tab | undefined;
    if (tab) layer = tab;
    else if (tabOpen && !el.closest('.band')) layer = 'none';
  }

  function cycleSleep() {
    sleep = SLEEP_CHOICES[(SLEEP_CHOICES.indexOf(sleep) + 1) % SLEEP_CHOICES.length];
    if (sleepTimer !== null) window.clearTimeout(sleepTimer);
    sleepTimer = null;
    if (sleep > 0) {
      sleepTimer = window.setTimeout(() => {
        videoEl?.pause();
        sleep = 0;
        sleepTimer = null;
      }, sleep * 60_000);
    }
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
    // a start the app asked for is kept to the millisecond; the host's resume point only when it is worth one
    const resume = session.resume_ms > 5000 && session.resume_ms / 1000 < duration - 10 ? session.resume_ms : 0;
    const start = (session.start_ms ?? resume) / 1000;
    if (start > 0) {
      v.currentTime = start;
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
    if (layer === 'stats') {
      sampleQuality();
    }
    if (!v.paused && !v.ended) {
      reportProgress('playing', false);
    }
  }

  function handlePlay() {
    playing = true;
    ended = false;
    paused = false;
    playError = '';
    if (videoEl) {
      videoEl.playbackRate = playbackSpeed;
    }
    bumpHud();
  }

  function handlePause() {
    playing = false;
    paused = !videoEl?.ended;
    reportProgress('paused', true);
    hudVisible = true;
    if (hideHudTimer !== null) {
      window.clearTimeout(hideHudTimer);
      hideHudTimer = null;
    }
  }

  function handleEnded() {
    playing = false;
    ended = true;
    reportProgress('stopped', true);
    if (session.next_episode && !upNextDismissed && sleep !== -1) {
      sendStopOnce();
      onPlayNext(session.next_episode.title_id, session.next_episode.file_id);
    } else {
      hudVisible = true;
      if (!session.next_episode && !asked) void ask(true);
    }
  }

  // a film nobody judged is asked its verdict; one already judged, only at the end, what to watch after it
  async function ask(atEnd: boolean) {
    asked = true;
    const r = await api.detail(session.title_id).catch(() => null);
    if (!r) return;
    detail = r.detail;
    if (r.detail.verdict === null) await setAsking('verdict');
    else if (atEnd) await setAsking(r.after_this);
  }

  async function answer(verdict: ApiVerdict) {
    const id = session.title_id;
    const landed = await api.setVerdict(id, verdict).then(
      () => true,
      () => false,
    );
    const r = landed ? await api.detail(id).catch(() => null) : null;
    await setAsking(r?.after_this ?? null);
  }

  // the question takes the remote on its first answer; once it goes, the remote goes back to the bar
  async function setAsking(next: 'verdict' | TitleItem | null) {
    asking = next;
    bumpHud();
    await tick();
    (askEl?.querySelector('button') ?? barEl)?.focus();
  }

  // a film's credits begin at its marked roll, else 5 % before its end (40 s at most); a rewind well before them
  // takes the question back
  let credits = $derived.by(() => {
    if (session.subtitle !== null || session.next_episode || !(duration > 0)) return 'none';
    const at = session.credits?.start_secs ?? duration - Math.min(40, duration * 0.05);
    return currentTime >= at ? 'in' : currentTime < at - 5 ? 'before' : 'near';
  });
  $effect(() => {
    if (credits === 'in' && !asked) void ask(false);
    else if (credits === 'before' && asked) {
      asked = false;
      if (asking) void setAsking(null);
    }
  });

  // the panel owns the remote while it is up, Try Again under it
  async function handleError() {
    playError = translate(lang, 'player.failed');
    playErrorDetail = videoEl?.error?.message ?? '';
    hudVisible = false;
    await tick();
    failEl?.querySelector('button')?.focus();
  }

  // the panel stays, the remote on it, until the new session replaces this one
  function retryPlay() {
    // from where it failed; one that never opened starts where this session would have
    onRetry(videoEl && videoEl.readyState >= 1 ? Math.round(videoEl.currentTime * 1000) : session.start_ms);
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
    detail = null;
    // a new session (a retry, the next episode) starts the remote on the bar, as the first one does
    queueMicrotask(() => barEl?.focus());
  });

  // the summary and genre the Info tab shows, read the first time it opens
  $effect(() => {
    if (layer !== 'info' || detail) return;
    void api
      .detail(session.title_id)
      .then((r) => (detail = r.detail))
      .catch(() => {});
  });

  // chapter frames are decoded only while the list is open
  $effect(() => {
    if (!chaptersEl) return;
    const starts = chapters.map((ch) => ch.start_ms / 1000);
    return chapterFrames(chaptersEl, mediaSrc, starts, (idx, url) => (chapterFrameUrls[idx] = url));
  });

  // the remote starts on the bar
  $effect(() => barEl?.focus());

  // the popover opens on its checked row
  $effect(() => {
    (menuEl?.querySelector<HTMLElement>('[aria-checked="true"]') ?? menuEl?.querySelector<HTMLElement>('button'))?.focus();
  });

  // Samples the bytes served once a second, only while the Stats tab is open.
  $effect(() => {
    if (layer !== 'stats') return;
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
      // the failure panel is modal: the arrows and Tab move between its buttons, back leaves, Enter and space are
      // the focused button's own, and every other key goes nowhere
      if (failEl) {
        const move = e.key === 'Tab' ? (e.shiftKey ? 'left' : 'right') : e.key.startsWith('Arrow') ? e.key.slice(5).toLowerCase() : null;
        if (move) {
          e.preventDefault();
          moveSpatialFocus(move as Direction, failEl);
        } else if (e.key === 'Escape' || e.key === 'Backspace') {
          e.preventDefault();
          exitPlayer();
        }
        return;
      }
      switch (e.key) {
        case 'Escape':
        case 'Backspace':
          e.preventDefault();
          barOnly = false;
          if (scrub !== null) {
            // nothing was sought yet: the film stays where it was
            if (settleTimer !== null) window.clearTimeout(settleTimer);
            settleTimer = null;
            scrub = null;
            mark = null;
          } else if (asking && !ended) {
            // the question over the credits goes and the credits go on; at the end it stays
            void setAsking(null);
          } else if (layer !== 'none') {
            closeLayer();
          } else if (hudVisible) {
            // as the remote's menu: the controls go first, the film on the next press
            if (hideHudTimer !== null) window.clearTimeout(hideHudTimer);
            hideHudTimer = null;
            hudVisible = false;
          } else {
            exitPlayer();
          }
          break;
        case 'Enter':
          barOnly = false;
          if (document.activeElement === barEl) {
            e.preventDefault();
            if (scrub !== null) commitScrub();
            else togglePlay();
          }
          break;
        case ' ':
        case 'k':
        case 'K':
          e.preventDefault();
          togglePlay();
          break;
        // left and right on the bar skip; anywhere else every arrow moves the focus, kept in an open popover
        case 'ArrowLeft':
        case 'ArrowRight':
        case 'ArrowUp':
        case 'ArrowDown': {
          e.preventDefault();
          const shown = hudVisible;
          const active = document.activeElement;
          if (askEl?.contains(active) && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
            bumpHud();
            moveSpatialFocus(e.key === 'ArrowLeft' ? 'left' : 'right', askEl);
            break;
          }
          const onBar = active === barEl || !containerEl?.contains(active);
          if ((onBar || !shown) && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
            if (e.repeat) hold(e.key === 'ArrowLeft');
            else tap(e.key === 'ArrowLeft');
            barEl?.focus();
            break;
          }
          barOnly = false;
          bumpHud();
          if (!shown || !containerEl?.contains(active)) {
            barEl?.focus();
          } else if (e.key === 'ArrowUp' && active instanceof HTMLElement && active.dataset.tab) {
            closeLayer();
          } else if (e.key === 'ArrowDown' && active instanceof HTMLElement && active.dataset.tab) {
            // down from a pill enters its tab on the choice in use, wherever the sliding rows are
            const band = containerEl?.querySelector('.band');
            (band?.querySelector<HTMLElement>('[aria-current]') ?? band?.querySelector<HTMLElement>('button'))?.focus();
          } else if (containerEl) {
            // the pills slide while a tab opens: a move out of its band goes by role, not by place
            const band = active?.closest('.band');
            const moved = moveSpatialFocus(e.key.slice(5).toLowerCase() as Direction, menuEl ?? band ?? containerEl);
            if (!moved && band && e.key === 'ArrowUp') {
              containerEl.querySelector<HTMLElement>(`[data-tab="${layer}"]`)?.focus();
            }
          }
          break;
        }
        case '-':
          e.preventDefault();
          adjustVolume(-0.1);
          break;
        case '=':
        case '+':
          e.preventDefault();
          adjustVolume(0.1);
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
          if (layer === 'stats') closeLayer();
          else containerEl?.querySelector<HTMLElement>('[data-tab="stats"]')?.focus();
          bumpHud();
          break;
      }
    }

    // the release of a held arrow ends its scan and lands it
    function onKeyUp(e: KeyboardEvent) {
      if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') release();
    }

    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('keyup', onKeyUp);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('keyup', onKeyUp);
      if (hideHudTimer !== null) window.clearTimeout(hideHudTimer);
      if (statusBannerTimer !== null) window.clearTimeout(statusBannerTimer);
      if (sleepTimer !== null) window.clearTimeout(sleepTimer);
      if (settleTimer !== null) window.clearTimeout(settleTimer);
      if (holdTimer !== null) window.clearInterval(holdTimer);
      sendStopOnce();
    };
  });
  let shownTime = $derived(scrub ?? currentTime);
  let played = $derived(duration > 0 ? Math.min(1, shownTime / duration) : 0);
</script>

<svelte:document onfullscreenchange={() => (fullscreen = document.fullscreenElement !== null)} />

{#snippet choice(label: string, selected: boolean, pick: () => void)}
  <button type="button" class="lit opt" aria-current={selected || undefined} onclick={pick}>{label}</button>
{/snippet}

<!-- a skip is a ten-second arrow round its number, a scan a circled pair of triangles with its speed outside -->
{#snippet stateMark(m: { back: boolean; speed: number })}
  {#if m.back && m.speed}<span class="speed">{m.speed}×</span>{/if}<svg
    class="mark"
    data-mark={`${m.speed ? 'scan' : 'skip'}-${m.back ? 'back' : 'forward'}`}
    viewBox="0 0 24 24"
    aria-hidden="true"
  >
    {#if m.speed}
      <circle cx="12" cy="12" r="10.5" /><path class="fill" d={m.back ? 'M11.5 8v8l-5-4zM17.5 8v8l-5-4z' : 'M6.5 8v8l5-4zM12.5 8v8l5-4z'} />
    {:else}
      <g transform={m.back ? 'matrix(-1 0 0 1 24 0)' : undefined}
        ><path d="M12 1.5A10.5 10.5 0 1 1 3.4 6" /><path d="M9.6 -0.6L12.4 1.5L9.6 3.6" /></g
      ><text x="12" y="15.6">10</text>
    {/if}
  </svg>{#if !m.back && m.speed}<span class="speed">{m.speed}×</span>{/if}
{/snippet}

{#snippet glyph(d: string)}
  <svg viewBox="0 0 24 24" aria-hidden="true"><path {d} /></svg>
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="player-root"
  bind:this={containerEl}
  onmousemove={bumpHud}
  onmousedown={bumpHud}
  onfocusin={followFocus}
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
    onseeked={() => {
      if (holdTimer === null && settleTimer === null) mark = null;
    }}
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
      )}
    </button>
  {/if}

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
          {translate(lang, 'player.advanceNow')}
        </button>
        <button type="button" class="btn btn-sm" onclick={() => (upNextDismissed = true)}>
          {translate(lang, 'player.advanceCancel')}
        </button>
      </div>
    </div>
  {/if}

  {#if playError}
    <div class="failure glass-panel" bind:this={failEl}>
      <p class="message">{playError}</p>
      {#if playErrorDetail}<p class="why">{playErrorDetail}</p>{/if}
      <div class="failure-actions">
        <button type="button" class="btn btn-primary" onclick={retryPlay}>{translate(lang, 'common.retry')}</button>
        <button type="button" class="btn" onclick={exitPlayer}>{translate(lang, 'common.back')}</button>
      </div>
    </div>
  {/if}

  <!-- under whatever stands at the foot, the controls or the question, so either reads over a bright picture -->
  <div class="scrim" class:hidden={(!hudVisible && layer === 'none' && !asking) || !!playError}></div>
  <div class="hud" class:hidden={(!hudVisible && layer === 'none') || !!playError} class:shifted={tabOpen} class:bar-only={barOnly}>
    <div class="chrome">
      {#if session.subtitle}
        <span class="context">{session.subtitle}</span>
      {/if}
      <div class="title-row">
        <h1>{session.title}</h1>
        <div class="rounds">
          {#if textTracks.length > 0 && !asking}
            <button
              type="button"
              class="round lit"
              class:open={layer === 'subtitles'}
              aria-label={translate(lang, 'player.subtitles')}
              onclick={() => (layer = layer === 'subtitles' ? 'none' : 'subtitles')}
            >
              {@render glyph('M5 5h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2zM7 12h4M13 12h4M7 15.5h6')}
            </button>
          {/if}
          {#if audioTracks.length > 0 && !asking}
            <button
              type="button"
              class="round lit"
              class:open={layer === 'audio'}
              aria-label={translate(lang, 'player.audio')}
              onclick={() => (layer = layer === 'audio' ? 'none' : 'audio')}
            >
              {@render glyph('M4 10v4M8 7v10M12 4v16M16 8v8M20 10.5v3')}
            </button>
          {/if}
          <button type="button" class="round lit" aria-label={translate(lang, 'player.back')} onclick={exitPlayer}>
            {@render glyph('M7 7l10 10M17 7L7 17')}
          </button>

          {#if layer === 'audio' || layer === 'subtitles'}
            <div class="menu glass-raised" role="menu" bind:this={menuEl}>
              {#if layer === 'audio'}
                {#each audioTracks as t (t.index)}
                  <button type="button" class="row lit" role="menuitemradio" aria-checked={t.enabled} onclick={() => selectAudio(t.index)}>
                    {t.label}
                  </button>
                {/each}
              {:else}
                <button
                  type="button"
                  class="row lit"
                  role="menuitemradio"
                  aria-checked={textTracks.every((t) => !t.showing)}
                  onclick={() => selectSubtitle(null)}
                >
                  {translate(lang, 'player.subtitlesOff')}
                </button>
                {#each textTracks as t (t.index)}
                  <button type="button" class="row lit" role="menuitemradio" aria-checked={t.showing} onclick={() => selectSubtitle(t.index)}>
                    {t.label}
                  </button>
                {/each}
                <div class="menu-head">{translate(lang, 'player.subtitleOffset')}</div>
                <div class="opts" data-focus-section="current">
                  <button type="button" class="lit opt t-tabular" onclick={() => nudgeSubtitleOffset(-SUBTITLE_OFFSET_STEP)}>-0.1s</button>
                  {@render choice(formatSubtitleOffset(subtitleOffset), true, resetSubtitleOffset)}
                  <button type="button" class="lit opt t-tabular" onclick={() => nudgeSubtitleOffset(SUBTITLE_OFFSET_STEP)}>+0.1s</button>
                </div>
                <div class="menu-head">{translate(lang, 'player.subtitleSize')}</div>
                <div class="opts" data-focus-section="current">
                  {#each SUB_SIZES as [sz, key] (sz)}
                    {@render choice(translate(lang, key), subtitleSize === sz, () => {
                      subtitleSize = sz;
                      persistPrefs();
                    })}
                  {/each}
                </div>
                <div class="menu-head">{translate(lang, 'player.subtitleStyle')}</div>
                <div class="opts" data-focus-section="current">
                  {#each SUB_STYLES as [st, key] (st)}
                    {@render choice(translate(lang, key), subtitleStyle === st, () => {
                      subtitleStyle = st;
                      persistPrefs();
                    })}
                  {/each}
                </div>
              {/if}
            </div>
          {/if}
        </div>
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
            bind:this={barEl}
            class="scrubber"
            type="range"
            min="0"
            max={duration > 0 ? duration : 1}
            step="0.5"
            value={shownTime}
            aria-label="Seek"
            oninput={(e) => seekTo(Number((e.currentTarget as HTMLInputElement).value))}
          />
        </div>
        <div class="times t-tabular">
          <span class="time-now" class:leads={mark?.back}
            >{#if mark?.back}{@render stateMark(mark)}{/if}{formatTimecode(shownTime)}{#if mark && !mark.back}{@render
                stateMark(mark)}{:else if paused && !mark}<svg class="mark" data-mark="paused" viewBox="0 0 24 24" aria-hidden="true"
                ><circle cx="12" cy="12" r="10.5" /><path d="M9.5 8v8M14.5 8v8" /></svg
              >{/if}</span
          >
          <span class="time-end">-{formatTimecode(Math.max(0, duration - shownTime))}</span>
        </div>
      </div>

      <!-- under the question the pills keep their place, so the bar stays where it is -->
      <div class="pills" role="tablist" data-focus-section="current" style:visibility={asking ? 'hidden' : null}>
        {#each tabs as tab (tab)}
          <button type="button" role="tab" class="pill-tab lit" data-tab={tab} aria-selected={layer === tab} onclick={(e) => e.currentTarget.focus()}>
            {translate(lang, TAB_KEYS[tab])}
          </button>
        {/each}
      </div>
    </div>

    {#if tabOpen}
      <div class="band">
        {#if layer === 'info'}
          <div class="poster"><img src={api.artworkUrl('poster', session.title_id)} alt="" onerror={(e) => (e.currentTarget as HTMLImageElement).remove()} /></div>
          <div class="info">
            <strong class="heading">{session.subtitle || session.title}</strong>
            {#if detail?.overview}<p class="summary">{detail.overview}</p>{/if}
            <div class="facts">
              {[detail?.genres[0], duration >= 30 ? formatDuration(duration, lang) : ''].filter(Boolean).join(' · ')}
              {#each badges as mark (mark)}<span class="mark">{mark}</span>{/each}
            </div>
          </div>
          <div class="actions">
            <button type="button" class="btn" onclick={() => seekTo(0)}>{translate(lang, 'player.fromBeginning')}</button>
            <button type="button" class="btn" onclick={cycleSleep}>
              {sleep === 0
                ? translate(lang, 'player.sleepOff')
                : sleep < 0
                  ? translate(lang, 'player.sleepAtEnd')
                  : translate(lang, 'player.sleepIn', { minutes: sleep })}
            </button>
          </div>
        {:else if layer === 'chapters'}
          <div
            class="chapters"
            data-focus-section="current"
            bind:this={chaptersEl}
          >
            {#each chapters as ch, idx (idx)}
              <button
                type="button"
                class="chapter"
                data-chapter={idx}
                aria-current={idx === currentChapterIndex || undefined}
                onclick={() => seekTo(ch.start_ms / 1000)}
              >
                {#if chapterFrameUrls[idx]}<img src={chapterFrameUrls[idx]} alt="" />{/if}
                {#if idx === currentChapterIndex}<span class="now">{translate(lang, 'player.chapterNow')}</span>{/if}
                <span>{ch.title}</span>
                <span class="t-tabular">{formatTimecode(ch.start_ms / 1000)}</span>
              </button>
            {/each}
          </div>
        {:else if layer === 'picture'}
          <div class="choices">
            <span>{translate(lang, 'player.speed')}</span>
            <div class="opts" data-focus-section="current">
              {#each PLAYBACK_SPEEDS as sp (sp)}
                {@render choice(`${formatSpeed(sp)}x`, playbackSpeed === sp, () => setPlaybackSpeed(sp))}
              {/each}
            </div>
            <span>{translate(lang, 'player.zoom')}</span>
            <div class="opts" data-focus-section="current">
              {#each ZOOM_MODES as zm (zm)}
                {@render choice(zoomLabel(zm), zoomMode === zm, () => setZoomMode(zm))}
              {/each}
            </div>
            <span>{translate(lang, 'player.fullscreen')}</span>
            <div class="opts" data-focus-section="current">
              {@render choice(translate(lang, 'player.on'), fullscreen, () => fullscreen || toggleFullscreen())}
              {@render choice(translate(lang, 'player.off'), !fullscreen, () => fullscreen && toggleFullscreen())}
            </div>
          </div>
        {:else}
          <dl class="stats t-tabular">
            <div><dt>{translate(lang, 'player.resolution')}</dt><dd>{videoWidth} x {videoHeight}</dd></div>
            <div><dt>{translate(lang, 'player.frames')}</dt><dd>{totalFrames} ({translate(lang, 'player.dropped')} {droppedFrames})</dd></div>
            <div><dt>{translate(lang, 'player.buffer')}</dt><dd>{bufferAheadSecs.toFixed(1)}s</dd></div>
            <div><dt>{translate(lang, 'player.throughput')}</dt><dd>{streamMBps === null ? '-' : `${streamMBps.toFixed(1)} MB/s`} · {(streamBytes / 1e6).toFixed(0)} MB</dd></div>
            <div><dt>{translate(lang, 'player.audio')}</dt><dd>{activeAudioLabel}</dd></div>
            <div><dt>{translate(lang, 'player.subtitles')}</dt><dd>{activeSubtitleLabel}</dd></div>
            <div><dt>{translate(lang, 'player.playback')}</dt><dd>{formatSpeed(playbackSpeed)}x · {zoomLabel(zoomMode)}</dd></div>
            <div><dt>{translate(lang, 'player.offset')}</dt><dd>{formatSubtitleOffset(subtitleOffset)}</dd></div>
            <div><dt>{translate(lang, 'player.time')}</dt><dd>{formatTimecode(currentTime)} / {formatTimecode(duration)}</dd></div>
            <div><dt>{translate(lang, 'player.source')}</dt><dd>{session.is_stitch_source ? 'Stitch AppSource' : 'HTTP Range'} · {jitless ? 'JITless' : 'JIT'}</dd></div>
            {#if currentChapter}
              <div><dt>{translate(lang, 'player.chapterLabel')}</dt><dd>{currentChapter.title}</dd></div>
            {/if}
          </dl>
        {/if}
      </div>
    {/if}
  </div>

  {#if asking}
    <div class="ask" bind:this={askEl}>
      <div class="ask-words">
        <span>{translate(lang, asking === 'verdict' ? 'player.verdictAsk' : 'player.afterThis')}</span>
        <strong>{asking === 'verdict' ? session.title : asking.name}</strong>
      </div>
      {#if asking === 'verdict'}
        {#each VERDICTS as [verdict, key, d] (verdict)}
          <button type="button" class="btn ask-glyph" aria-label={translate(lang, key)} onclick={() => answer(verdict)}>
            <svg viewBox="0 0 24 24" aria-hidden="true" class:down={verdict === 'down'}><path {d} /></svg>
          </button>
        {/each}
      {:else}
        {@const proposal = asking}
        <button type="button" class="btn btn-primary" onclick={() => void api.queueTonight(proposal.id).finally(() => setAsking(null))}>
          {translate(lang, 'player.afterThisYes')}
        </button>
        <button type="button" class="btn" onclick={() => setAsking(null)}>{translate(lang, 'player.afterThisNo')}</button>
      {/if}
    </div>
  {/if}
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

  /* fit and medium are the element's own look */
  .video-el.zoom-fill {
    object-fit: cover;
  }

  .video-el.zoom-stretch {
    object-fit: fill;
  }

  .video-el.sub-size-small {
    --cue-size: 0.85em;
  }

  .video-el.sub-size-large {
    --cue-size: 1.32em;
  }

  .video-el.sub-style-outline {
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

  /* the native player's measures: title row 802, bar 903, times 925, pills 968, a tab's band 794 once the rest moves up 284 */
  .hud,
  .scrim {
    position: absolute;
    inset: 0;
    transition: opacity var(--dur-overlay-out) var(--ease-calm);
    pointer-events: none;
  }

  .scrim {
    background: linear-gradient(to top, rgba(11, 11, 15, 0.86), rgba(11, 11, 15, 0.5) 230px, transparent 460px) bottom / 100% 460px no-repeat;
  }

  .hud.hidden,
  .scrim.hidden {
    opacity: 0;
  }

  .chrome {
    position: absolute;
    left: var(--gutter);
    right: var(--gutter);
    bottom: 44px;
    display: flex;
    flex-direction: column;
    pointer-events: auto;
    transition: translate 350ms var(--ease-calm);
  }

  .hud.shifted .chrome {
    translate: 0 -284px;
  }

  .hud.hidden .chrome {
    pointer-events: none;
  }

  .context {
    margin: 0 0 14px 4px;
    font-size: 25px;
    font-weight: 500;
    line-height: 30px;
    color: var(--white);
  }

  .title-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s40);
    height: 69px;
  }

  h1 {
    margin: 0 0 0 4px;
    font-size: 57px;
    font-weight: 700;
    line-height: 69px;
    color: var(--white);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .rounds {
    position: relative;
    display: flex;
    gap: var(--s24);
  }

  .round,
  .pill-tab,
  .opt {
    background: var(--glass-control);
    backdrop-filter: blur(22px) saturate(140%);
    color: var(--text);
  }

  .round {
    display: grid;
    place-items: center;
    width: 66px;
    height: 66px;
    border-radius: 50%;
  }

  .round svg {
    width: 30px;
    height: 30px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .opt[aria-current='true'] {
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .round.open,
  .pill-tab[aria-selected='true'] {
    background: var(--glass-raised);
  }

  .chapter:focus-visible {
    outline: none;
    background: var(--white);
    color: var(--on-white);
    transform: scale(var(--focus-wide));
  }

  .menu {
    position: absolute;
    right: 0;
    bottom: calc(100% + var(--s16));
    width: 450px;
    max-height: 700px;
    overflow-y: auto;
    padding: 12px;
    border-radius: 36px;
    display: flex;
    flex-direction: column;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--s16);
    min-height: 66px;
    padding: 0 20px 0 56px;
    border-radius: 18px;
    font-size: var(--type-caption);
    text-align: left;
  }

  .row[aria-checked='true']::before {
    content: '\2713';
    margin-left: -36px;
    width: 20px;
  }

  .menu-head {
    margin: var(--s16) 20px var(--s8);
    font-size: 20px;
    color: var(--text-secondary);
  }

  .menu .opts {
    padding: 0 12px;
  }

  .scrub-block {
    margin-top: 32px;
  }

  .scrubber-wrap {
    position: relative;
    height: 14px;
  }

  .chapter-ticks {
    position: absolute;
    inset: 2px 0;
    pointer-events: none;
    z-index: 2;
  }

  .chapter-tick {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    translate: -1px 0;
    background: rgba(11, 11, 15, 0.6);
  }

  /* the played part white over a translucent track, the needle a white tick at its end */
  .scrubber {
    appearance: none;
    position: absolute;
    inset: 2px 0;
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
    width: 2px;
    height: 17px;
    background: var(--white);
  }

  .scrubber:focus-visible::-webkit-slider-thumb {
    width: 4px;
    height: 30px;
  }

  .times {
    position: relative;
    height: 28px;
    margin-top: 8px;
    font-size: var(--type-caption);
    font-weight: 600;
    color: var(--white);
  }

  /* under the needle, kept inside the bar's ends */
  .time-now {
    position: absolute;
    left: clamp(0px, calc(var(--played) * 100% - 1.2em), calc(100% - 6em));
  }

  .time-end {
    position: absolute;
    right: 0;
  }

  .mark {
    width: 35px;
    height: 35px;
    margin: -4px 0 0 10px;
    vertical-align: middle;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
  }

  .leads .mark {
    margin: -4px 10px 0 0;
  }

  .mark .fill,
  .mark text {
    fill: currentColor;
    stroke: none;
  }

  .mark text {
    font-size: 8px;
    font-weight: 700;
    text-anchor: middle;
  }

  .speed {
    margin: 0 8px;
  }

  /* a skip or a scan from a hidden overlay draws the bar alone */
  .hud.bar-only .context,
  .hud.bar-only .title-row,
  .hud.bar-only .pills {
    visibility: hidden;
  }

  .pills {
    display: flex;
    gap: var(--s16);
    margin: 15px 0 0 -4px;
  }

  .pill-tab {
    height: 68px;
    padding: 0 34px;
    border-radius: var(--radius-pill);
    font-size: var(--type-body);
    font-weight: 500;
  }

  .band {
    position: absolute;
    left: var(--gutter);
    right: var(--gutter);
    bottom: 36px;
    height: 250px;
    display: flex;
    border-radius: 36px;
    background: var(--glass-panel);
    backdrop-filter: blur(22px) saturate(140%);
    pointer-events: auto;
    animation: band-in 350ms var(--ease-calm);
  }

  @keyframes band-in {
    from {
      opacity: 0;
      translate: 0 24px;
    }
  }

  .poster {
    flex: none;
    width: 136px;
    height: 204px;
    margin: 23px;
    border-radius: var(--radius-poster);
    overflow: hidden;
    background: var(--glass-well);
  }

  .poster img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .info {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--s8);
    padding: 33px 0 33px 17px;
  }

  .heading {
    font-size: 31px;
    color: var(--white);
  }

  .summary {
    max-width: 1024px;
    margin: 0;
    font-size: 24px;
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .facts {
    margin-top: auto;
    display: flex;
    align-items: center;
    gap: var(--s16);
    font-size: 24px;
    font-weight: 500;
    color: var(--white);
  }

  .mark {
    padding: 2px 6px;
    border-radius: 4px;
    background: rgba(244, 241, 250, 0.85);
    color: var(--on-white);
    font-size: 17px;
    font-weight: 700;
  }

  .actions {
    display: flex;
    flex-direction: column;
    gap: var(--s16);
    margin: 50px 46px 0 var(--s40);
  }

  .actions .btn {
    width: 368px;
    min-height: 68px;
    font-size: 28px;
    font-weight: 500;
  }

  .chapters {
    display: flex;
    gap: var(--s40);
    padding: 11px 0;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .chapter {
    position: relative;
    isolation: isolate;
    overflow: hidden;
    flex: none;
    width: 320px;
    height: 228px;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    gap: 2px;
    padding: 14px;
    border-radius: 20px;
    background: var(--glass-well);
    font-size: 24px;
    text-align: left;
    color: var(--white);
    transition: transform var(--dur-focus) ease-out;
  }

  .chapter img {
    position: absolute;
    inset: 0;
    z-index: -1;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .chapter::after {
    content: '';
    position: absolute;
    inset: 0;
    z-index: -1;
    background: linear-gradient(transparent 50%, rgb(11 11 15 / 0.7));
  }

  .chapter .now {
    font-size: 17px;
    font-weight: 600;
    text-transform: uppercase;
    color: var(--text-secondary);
  }

  .choices {
    flex: 1;
    display: grid;
    grid-template-columns: 360px 1fr;
    align-content: center;
    row-gap: var(--s16);
    padding: 0 var(--s40);
    font-size: 24px;
    color: var(--text-secondary);
  }

  .choices > span {
    align-self: center;
  }

  .opts {
    display: flex;
    gap: var(--s8);
  }

  .opt {
    height: 48px;
    padding: 0 20px;
    border-radius: var(--radius-pill);
    font-size: 24px;
  }


  .stats {
    flex: 1;
    display: grid;
    grid-auto-flow: column;
    grid-template-rows: repeat(4, 50px);
    grid-template-columns: repeat(3, minmax(0, 1fr));
    column-gap: var(--s40);
    margin: 0;
    padding: 25px var(--s40) 0;
  }

  .stats div {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--s16);
    min-width: 0;
  }

  .stats dt {
    font-size: 22px;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .stats dd {
    margin: 0;
    font-size: 24px;
    color: var(--white);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .skip-pill {
    position: absolute;
    right: var(--gutter);
    bottom: 300px;
    z-index: 15;
  }

  /* tvOS's AskRow: the words over the bottom margin, the answers in a row at its right, both on the same baseline */
  .ask {
    position: absolute;
    left: 84px;
    right: 84px;
    bottom: 44px;
    display: flex;
    align-items: flex-end;
    gap: 20px;
  }

  .ask-words {
    flex: 1;
    min-width: 0;
    margin-right: 20px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .ask-words span {
    font-size: var(--type-caption);
    color: rgba(255, 255, 255, 0.6);
  }

  .ask-words strong {
    font-size: 57px;
    font-weight: 700;
    color: var(--white);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .ask .btn {
    font-size: var(--type-body);
  }

  .ask-glyph {
    padding: 16px 20px;
  }

  .ask-glyph svg {
    width: 22px;
    height: 22px;
    fill: currentColor;
  }

  .ask-glyph svg.down {
    rotate: 180deg;
  }

  .upnext-card {
    position: absolute;
    right: var(--gutter);
    bottom: 300px;
    z-index: 16;
    padding: 18px 20px;
    max-width: 420px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .upnext-actions {
    display: flex;
    gap: 8px;
  }

  .failure {
    position: absolute;
    z-index: 25;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: max-content;
    max-width: 1000px;
    padding: var(--s40);
    display: flex;
    flex-direction: column;
    gap: var(--s16);
  }

  .failure p {
    margin: 0;
  }

  .message {
    font-size: var(--type-body);
    color: var(--white);
  }

  .why {
    color: var(--text-muted);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
  }

  .failure-actions {
    display: flex;
    gap: 20px;
    padding-top: var(--s16);
  }

  .failure .btn {
    font-size: var(--type-body);
  }

  .status-pill {
    position: absolute;
    top: 72px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 19;
    padding: 8px 16px;
    border-radius: var(--radius-pill);
    font-size: 20px;
    color: var(--white);
    pointer-events: none;
  }
</style>
