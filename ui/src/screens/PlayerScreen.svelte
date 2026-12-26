<script lang="ts">
  import { api } from '../lib/api.ts';
  import { chapterFrames } from '../lib/chapterFrames.ts';
  import { moveSpatialFocus, type Direction } from '../lib/focus.ts';
  import { formatDuration, formatEpisodeLabel, formatTimecode, mediaMarks } from '../lib/format.ts';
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
  import Logo from '../components/Logo.svelte';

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
  type Tab = 'info' | 'chapters' | 'picture' | 'stats';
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
  // an episode reads "S02E05 - Its name" from the host: its name heads the panel, its place under it
  let heading = $derived.by(() => {
    const [, season, episode, name] = /^S(\d+)E(\d+)(?: - (.+))?$/.exec(session.subtitle ?? '') ?? [];
    if (!season) return { title: session.subtitle || session.title, place: '' };
    const place = translate(lang, 'home.episodeLong', { season: Number(season), episode: Number(episode) });
    return name ? { title: name, place } : { title: place, place: '' };
  });
  // the bar's pieces as shares of the film; one under a hundredth of it joins the one before
  let pieces = $derived.by(() => {
    const cuts = [0];
    for (const ch of duration > 0 ? chapters : []) {
      const at = ch.start_ms / 1000 / duration;
      if (at - cuts[cuts.length - 1] >= 0.01 && at <= 0.99) cuts.push(at);
    }
    return cuts.map((from, i) => ({ from, share: (cuts[i + 1] ?? 1) - from }));
  });
  let tabs = $derived<Tab[]>(chapters.length > 0 ? ['info', 'chapters', 'picture', 'stats'] : ['info', 'picture', 'stats']);
  let menuOpen = $derived(layer === 'audio' || layer === 'subtitles');
  let tabOpen = $derived(layer !== 'none' && !menuOpen);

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

  function resetHud(visible = true) {
    if (hideHudTimer !== null) window.clearTimeout(hideHudTimer);
    hideHudTimer = null;
    hudVisible = visible;
  }

  function bumpHud() {
    resetHud();
    if (playing && layer === 'none' && !asking) {
      hideHudTimer = window.setTimeout(() => {
        hudVisible = false;
        hideHudTimer = null;
        barOnly = false;
        if (holdTimer === null) mark = null;
      }, 3200);
    }
  }

  // the last pointer was a finger: it shows and hides the controls, where a mouse pauses
  let touch = false;
  // a mouse or a finger was used, so the way out is drawn; a remote has its own
  let pointed = $state(false);
  let lastTap = { at: -Infinity, side: 0 };
  let tapTimer: number | null = null;

  function onPointer(e: PointerEvent) {
    touch = e.pointerType !== 'mouse';
    pointed = true;
    if (!touch) barOnly = false;
    if (!touch || hudVisible) bumpHud();
  }

  function clickPicture(e: MouseEvent) {
    if (!touch) return togglePlay();
    if (playError) return;
    const third = Math.floor((e.clientX / window.innerWidth) * 3) - 1;
    const again = third !== 0 && third === lastTap.side && e.timeStamp - lastTap.at < 300;
    lastTap = { at: e.timeStamp, side: third };
    if (tapTimer !== null) window.clearTimeout(tapTimer);
    tapTimer = null;
    if (again) tap(third < 0);
    // at the sides a second tap may follow
    else if (third !== 0) tapTimer = window.setTimeout(toggleHud, 300);
    else toggleHud();
  }

  function toggleHud() {
    tapTimer = null;
    if (layer !== 'none') return closeLayer();
    if (hudVisible && !barOnly) return resetHud(false);
    barOnly = false;
    bumpHud();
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

  function cancelScrub() {
    if (settleTimer !== null) window.clearTimeout(settleTimer);
    if (holdTimer !== null) {
      window.clearInterval(holdTimer);
      mark = null;
    }
    settleTimer = holdTimer = null;
    scrub = null;
  }

  function moveScrub(delta: number) {
    const max = Number.isFinite(videoEl?.duration) ? (videoEl?.duration ?? 0) : duration;
    scrub = Math.max(0, Math.min(max, (scrub ?? currentTime) + delta));
  }

  function commitScrub() {
    if (scrub !== null) seekTo(scrub);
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
      if (match !== -1) enableAudio(v.audioTracks, audioTracks[match].index);
    }

    if (!autoSubApplied && preferredSubtitleLang && textTracks.length > 0) {
      if (preferredSubtitleLang === 'off') enableSubtitle(v.textTracks, null);
      else {
        const match = matchPreferredTrack(textTracks, preferredSubtitleLang);
        if (match !== -1) enableSubtitle(v.textTracks, textTracks[match].index);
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
    void api.reportWatch(session.session_id, session.file_id, pos, dur, state).catch(() => {});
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
    seekTo(Math.min(max || 0, v.currentTime + deltaSecs));
  }

  function seekTo(targetSecs: number) {
    const v = videoEl;
    if (!v) return;
    cancelScrub();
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

  function enableAudio(tracks: AudioTrackListLike, index: number) {
    autoAudioApplied = true;
    for (let i = 0; i < tracks.length; i++) tracks[i].enabled = i === index;
  }

  function selectAudio(index: number) {
    const tracks = videoEl?.audioTracks;
    if (!tracks?.[index]) return;
    enableAudio(tracks, index);
    const chosenLang = normalizeLangCode(tracks[index].language);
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

  function enableSubtitle(tracks: TextTrackList, index: number | null) {
    autoSubApplied = true;
    for (let i = 0; i < tracks.length; i++) {
      const track = tracks[i];
      if (track.kind === 'subtitles' || track.kind === 'captions') {
        track.mode = i === index ? 'showing' : 'disabled';
      }
    }
  }

  function selectSubtitle(index: number | null) {
    const tracks = videoEl?.textTracks;
    if (!tracks || (index !== null && !tracks[index])) return;
    enableSubtitle(tracks, index);
    void api
      .patchPrefs({
        subtitles_enabled: index !== null,
        preferred_subtitle_lang: index === null ? 'off' : normalizeLangCode(tracks[index].language),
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
    if (hudVisible) bumpHud();
  }

  function handlePause() {
    playing = false;
    paused = !videoEl?.ended;
    reportProgress('paused', true);
    resetHud();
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
    // MEDIA_ERR_DECODE: the source answered, in what this device cannot decode
    const unplayable = videoEl?.error?.code === 3;
    playError = translate(lang, unplayable ? 'player.unplayable' : 'player.failed');
    playErrorDetail = videoEl?.error?.message ?? '';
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
    resetHud();
    barOnly = false;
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
    if (layer !== 'stats' || playError) return;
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
    const timer = playing ? window.setInterval(poll, 1000) : undefined;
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
            cancelScrub();
            mark = null;
          } else if (asking && !ended) {
            // the question over the credits goes and the credits go on; at the end it stays
            void setAsking(null);
          } else if (layer !== 'none') {
            closeLayer();
          } else if (hudVisible) {
            // as the remote's menu: the controls go first, the film on the next press
            resetHud(false);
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
            // the tabs and the track buttons are one row: the wide bar over them is not between the two
            const row = e.key === 'ArrowLeft' || e.key === 'ArrowRight' ? active?.closest('.controls') : null;
            const moved = moveSpatialFocus(e.key.slice(5).toLowerCase() as Direction, menuEl ?? band ?? row ?? containerEl);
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
      if (holdTimer !== null && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) commitScrub();
    }

    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('keyup', onKeyUp);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('keyup', onKeyUp);
      if (hideHudTimer !== null) window.clearTimeout(hideHudTimer);
      if (statusBannerTimer !== null) window.clearTimeout(statusBannerTimer);
      if (sleepTimer !== null) window.clearTimeout(sleepTimer);
      if (tapTimer !== null) window.clearTimeout(tapTimer);
      cancelScrub();
      sendStopOnce();
      // Release the decoder after reading the position, even if the detached video survives.
      videoEl?.removeAttribute('src');
      videoEl?.load();
    };
  });
  let shownTime = $derived(scrub ?? currentTime);
  let played = $derived(duration > 0 ? Math.min(1, shownTime / duration) : 0);
  // in minutes, read again as the film moves or the controls come back: the words change once a minute
  let nowMinute = $derived.by(() => {
    void [currentTime, hudVisible];
    return Math.floor(Date.now() / 60_000);
  });
  let endMinute = $derived.by(() => {
    void hudVisible;
    return duration > 0 ? Math.floor((Date.now() + ((duration - currentTime) * 1000) / playbackSpeed) / 60_000) : null;
  });

  function clock(minute: number): string {
    return new Date(minute * 60_000).toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' });
  }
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

<!-- for a pointer or a finger alone: the remote acts on the bar, and a press leaves the focus there -->
{#snippet pointerButton(name: string, label: string, d: string, act: () => void)}
  <button
    type="button"
    class={`round lit ${name}`}
    tabindex="-1"
    aria-label={translate(lang, label)}
    onmousedown={(e) => e.preventDefault()}
    onclick={act}>{@render glyph(d)}</button
  >
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="player-root"
  class:asking={!!asking}
  bind:this={containerEl}
  onpointermove={onPointer}
  onpointerdown={onPointer}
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
    onclick={clickPicture}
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
  <div
    class="hud"
    class:hidden={(!hudVisible && layer === 'none') || !!playError}
    class:shifted={tabOpen}
    class:replaced={layer !== 'none'}
    class:bar-only={barOnly}
  >
    <div class="top" class:pointed>
      {@render pointerButton('exit', 'player.back', 'M14.5 6l-6 6 6 6', exitPlayer)}
      <Logo titleId={session.title_id} name={session.title} />
      <div class="clock t-tabular">
        {clock(nowMinute)}
        {#if endMinute !== null}<span>{translate(lang, 'player.endsAt', { time: clock(endMinute) })}</span>{/if}
      </div>
    </div>

    <div class="foot">
      {#if activeSkip && !menuOpen}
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

      {#if showUpNext && session.next_episode && !menuOpen}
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

      {#if menuOpen}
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

      <div class="panel glass-panel">
        <div class="heading">
          <strong class="t-headline">{heading.title}</strong>
          {#if heading.place}<span>{heading.place}</span>{/if}
        </div>
        <div class="tags">
          {#each mediaMarks(session.media) as mark (mark)}<span class="tag">{mark}</span>{/each}
        </div>

        <div class="scrubber-wrap" style:--played={played}>
          {#each pieces as p (p.from)}<span class="piece" style:--from={p.from} style:--share={p.share}></span>{/each}
          <!-- a drag shows where it would land and seeks once, on the release -->
          <input
            bind:this={barEl}
            class="scrubber"
            type="range"
            min="0"
            max={duration > 0 ? duration : 1}
            step="0.5"
            value={shownTime}
            aria-label="Seek"
            oninput={(e) => {
              cancelScrub();
              scrub = Number(e.currentTarget.value);
              bumpHud();
            }}
            onchange={commitScrub}
          />
        </div>

        <div class="controls">
          <span class="time-now t-tabular" class:leads={mark?.back}
            >{#if mark?.back}{@render stateMark(mark)}{/if}{formatTimecode(shownTime)}{#if mark && !mark.back}{@render
                stateMark(mark)}{:else if paused && !mark}<svg class="mark" data-mark="paused" viewBox="0 0 24 24" aria-hidden="true"
                ><circle cx="12" cy="12" r="10.5" /><path d="M9.5 8v8M14.5 8v8" /></svg
              >{/if}</span
          >

          {#if !asking}
            <div class="pills" role="tablist" data-focus-section="current">
              {#each tabs as tab (tab)}
                <button type="button" role="tab" class="pill-tab lit" data-tab={tab} aria-selected={layer === tab} onclick={(e) => e.currentTarget.focus()}>
                  {translate(lang, TAB_KEYS[tab])}
                </button>
              {/each}
            </div>
          {/if}

          <div class="transport">
            {@render pointerButton('', 'player.skipBack', 'M11 6 5 12l6 6M19 6l-6 6 6 6', () => tap(true))}
            {@render pointerButton(playing ? 'toggle' : 'toggle play', playing ? 'player.pause' : 'player.play', playing ? 'M8.5 5.5v13M15.5 5.5v13' : 'M8 5.2v13.6L19 12z', togglePlay)}
            {@render pointerButton('', 'player.skipForward', 'm13 6 6 6-6 6M5 6l6 6-6 6', () => tap(false))}
          </div>

          {#if !asking}
            <div class="tools">
              {#if textTracks.length > 0}
                <button
                  type="button"
                  class="round lit"
                  class:open={layer === 'subtitles'}
                  aria-label={translate(lang, 'player.subtitles')}
                  onclick={() => (layer = layer === 'subtitles' ? 'none' : 'subtitles')}
                >
                  {@render glyph('M6.9 5.5h10.2a3.4 3.4 0 0 1 3.4 3.4v6.2a3.4 3.4 0 0 1-3.4 3.4H6.9a3.4 3.4 0 0 1-3.4-3.4V8.9a3.4 3.4 0 0 1 3.4-3.4zM7.5 14.5h4M14.5 14.5h2M7.5 11h2M12.5 11h4')}
                </button>
              {/if}
              {#if audioTracks.length > 0}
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
            </div>
          {/if}
          <span class="time-end t-tabular">-{formatTimecode(Math.max(0, duration - shownTime))}</span>
        </div>
      </div>
    </div>

    {#if tabOpen}
      <div class="band glass-panel">
        {#if layer === 'info'}
          <div class="poster"><img src={api.artworkUrl('poster', session.title_id)} alt="" onerror={(e) => (e.currentTarget as HTMLImageElement).remove()} /></div>
          <div class="info">
            <strong class="t-headline">{heading.title}</strong>
            {#if detail?.overview}<p class="summary">{detail.overview}</p>{/if}
            <div class="facts">
              {[heading.place, detail?.genres[0], duration >= 30 ? formatDuration(duration, lang) : ''].filter(Boolean).join(' · ')}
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
    <div class="ask glass-panel" bind:this={askEl}>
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
    touch-action: manipulation;
    /* clear of the screen's foot, and what an open tab or the question takes there */
    --foot: 4rem;
    --under: 15.625rem;
  }

  .video-el {
    width: 100%;
    height: 100%;
    object-fit: contain;
    background: #000;
    --cue-size: 1.05em;
    --cue-bg: transparent;
    --cue-shadow:
      0 2px 0.375rem rgba(0, 0, 0, 0.95),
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
      0 2px 0.375rem rgba(0, 0, 0, 0.96),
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
    --cue-shadow: 0 2px 0.625rem rgba(0, 0, 0, 0.85);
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

  .hud,
  .scrim {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }

  .scrim {
    background:
      linear-gradient(to top, rgb(var(--ink) / 0.6), transparent 46%),
      linear-gradient(to bottom, rgb(var(--ink) / 0.55), transparent 22%);
  }

  /* each glass fades itself: one under a parent that fades has nothing behind it to blur */
  .scrim,
  .top,
  .panel {
    transition: opacity 400ms var(--ease-calm);
  }

  .scrim.hidden,
  .hud.hidden :is(.top, .panel, .menu, .band),
  .hud.bar-only .top {
    opacity: 0;
  }

  .hud :is(.panel, .menu, .band, .skip-pill, .upnext-card),
  .top.pointed .exit {
    pointer-events: auto;
  }

  .hud.hidden :is(.panel, .menu, .band, .exit) {
    pointer-events: none;
  }

  .top {
    position: absolute;
    top: var(--overscan);
    left: var(--gutter);
    right: var(--gutter);
    display: flex;
    align-items: center;
    gap: var(--s24);
  }

  .top :global(.logo) {
    width: 22rem;
    height: 4.5rem;
    margin: 0;
    align-items: center;
    justify-content: flex-start;
    text-align: left;
  }

  .top :global(.logo img) {
    object-position: left center;
  }

  .top :global(.title) {
    flex: none;
    width: max-content;
    max-width: 50vw;
    font-size: 3.5rem;
  }

  .top :global(.title.wrapped) {
    font-size: 2rem;
  }

  .top .exit {
    order: 1;
    margin-left: auto;
    opacity: 0;
    transition: opacity 400ms var(--ease-calm);
  }

  .top.pointed .exit {
    opacity: 1;
  }

  .clock {
    order: 2;
    font-size: 1.625rem;
    font-weight: 500;
    text-align: right;
    white-space: nowrap;
    color: var(--white);
    text-shadow: 0 0 1rem rgb(0 0 0 / 0.4);
  }

  .clock span {
    display: block;
    margin-top: 0.25rem;
    font-size: 1.375rem;
    color: var(--text-secondary);
  }

  .foot {
    position: absolute;
    inset: 10rem var(--gutter) var(--foot);
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    justify-content: flex-end;
    gap: var(--s24);
    transition: translate 350ms var(--ease-calm);
  }

  .hud.shifted .foot,
  .asking .foot {
    translate: 0 calc(-1 * var(--under) - var(--s16));
  }

  .player-root.asking {
    --under: 7rem;
  }

  .panel {
    flex: none;
    width: 100%;
    display: grid;
    grid-template:
      'head head tags' auto
      'bar bar bar' auto
      'left play right' auto / minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: center;
    padding: 2.125rem 2.5rem 1.875rem;
    border-radius: 2.75rem;
  }

  .heading {
    grid-area: head;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    gap: 0.25rem;
    font-size: var(--type-caption);
    color: var(--text-secondary);
  }

  .heading > *,
  .info strong {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tags {
    grid-area: tags;
    align-self: end;
    justify-self: end;
    display: flex;
    gap: 0.625rem;
  }

  .tag {
    display: grid;
    place-items: center;
    height: 2.125rem;
    padding: 0 0.6875rem;
    border-radius: var(--radius-badge);
    box-shadow: inset 0 0 0 1.5px rgb(255 255 255 / 0.28);
    font-size: 1.25rem;
    font-weight: 650;
    white-space: nowrap;
    color: var(--text-secondary);
  }

  .scrubber-wrap {
    grid-area: bar;
    position: relative;
    height: 0.75rem;
    margin: 1.75rem 0 1.5rem;
  }

  .piece {
    --end: calc((var(--played) - var(--from)) / var(--share) * 100%);
    position: absolute;
    inset: 0 auto 0 calc(var(--from) * (100% + 0.4375rem));
    width: calc(var(--share) * (100% + 0.4375rem) - 0.4375rem);
    border-radius: 0.375rem;
    background: linear-gradient(to right, var(--white) var(--end), rgb(255 255 255 / 0.26) var(--end));
  }

  /* the pieces are the bar's picture; the range over them is its needle and its reach */
  .scrubber {
    appearance: none;
    position: absolute;
    inset: 50% 0 auto;
    translate: 0 -50%;
    width: 100%;
    height: 2.75rem;
    margin: 0;
    background: none;
    cursor: pointer;
    outline: none;
  }

  .scrubber::-webkit-slider-thumb {
    appearance: none;
    width: 0.375rem;
    height: 0.75rem;
    border-radius: 0.1875rem;
    background: var(--white);
  }

  .scrubber:focus-visible::-webkit-slider-thumb {
    height: 2.125rem;
    box-shadow: 0 0.125rem 0.75rem rgb(0 0 0 / 0.5);
  }

  /* a row for the remote alone: each layout places what it holds */
  .controls {
    display: contents;
  }

  .time-now,
  .time-end {
    font-size: 1.5rem;
    font-weight: 500;
    white-space: nowrap;
    color: var(--white);
  }

  .time-now {
    grid-area: left;
    justify-self: start;
  }

  .time-end {
    grid-area: right;
    justify-self: end;
  }

  .mark {
    width: 2rem;
    height: 2rem;
    margin: -0.25rem 0 0 0.625rem;
    vertical-align: middle;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
  }

  .leads .mark {
    margin: -0.25rem 0.625rem 0 0;
  }

  .mark .fill,
  .mark text {
    fill: currentColor;
    stroke: none;
  }

  .mark text {
    font-size: 0.5rem;
    font-weight: 700;
    text-anchor: middle;
  }

  .speed {
    margin: 0 0.5rem;
  }

  /* a skip or a scan from a hidden overlay draws the bar alone */
  .hud.bar-only .panel {
    background: none;
    backdrop-filter: none;
    -webkit-backdrop-filter: none;
    box-shadow: none;
  }

  .hud.bar-only :is(.heading, .tags, .pills, .transport, .tools) {
    visibility: hidden;
  }

  /* past the time and its mark, whatever either reads */
  .pills {
    grid-area: left;
    justify-self: start;
    margin-left: 11rem;
    display: flex;
  }

  .pill-tab,
  .opt {
    border-radius: var(--radius-pill);
    font-weight: 500;
    white-space: nowrap;
  }

  .pill-tab {
    height: 3.5rem;
    padding: 0 1.125rem;
    font-size: 1.375rem;
    color: var(--text-secondary);
  }

  .round.open,
  .pill-tab[aria-selected='true'],
  .opt[aria-current='true'] {
    background: rgb(255 255 255 / 0.22);
    color: var(--white);
  }

  .round {
    flex: none;
    display: grid;
    place-items: center;
    width: 4.125rem;
    height: 4.125rem;
    border-radius: 50%;
  }

  .tools .round,
  .exit,
  .opt {
    background: var(--glass-control);
    box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.2), inset 0 0 0 1px rgb(255 255 255 / 0.07);
  }

  .round svg {
    width: 1.875rem;
    height: 1.875rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .transport {
    grid-area: play;
    display: flex;
    align-items: center;
    gap: 1.25rem;
  }

  .transport .round {
    width: 4.875rem;
    height: 4.875rem;
  }

  .transport .round svg {
    width: 2.125rem;
    height: 2.125rem;
  }

  .transport .toggle {
    width: 5.75rem;
    height: 5.75rem;
    background: var(--lit);
    color: var(--on-white);
  }

  .transport .toggle svg {
    width: 2.375rem;
    height: 2.375rem;
    stroke-width: 4;
  }

  .transport .play svg {
    fill: currentColor;
    stroke-width: 2;
  }

  .tools {
    grid-area: right;
    justify-self: end;
    margin-right: 7.5rem;
    display: flex;
    gap: 0.875rem;
  }

  .menu {
    flex: 0 1 auto;
    min-height: 0;
    width: min(30rem, 100%);
    overflow-y: auto;
    scrollbar-width: none;
    padding: 0.75rem;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--s16);
    width: 100%;
    min-height: 4.4rem;
    padding: 0 1.25rem 0 3.5rem;
    border-radius: var(--radius-row);
    font-size: var(--type-caption);
    text-align: left;
  }

  .row[aria-checked='true']::before {
    content: '\2713';
    margin-left: -2.25rem;
    width: 1.25rem;
  }

  .menu-head {
    margin: var(--s16) 1.25rem var(--s8);
    font-size: 1.25rem;
    color: var(--text-secondary);
  }

  .menu .opts {
    padding: 0 0.75rem 0.25rem;
  }

  .band,
  .ask {
    position: absolute;
    left: var(--gutter);
    right: var(--gutter);
    bottom: var(--foot);
    min-height: var(--under);
    display: flex;
    border-radius: 2.75rem;
    animation: band-in 350ms var(--ease-calm);
  }

  .band {
    height: var(--under);
    overflow: hidden;
  }

  @keyframes band-in {
    from {
      opacity: 0;
      translate: 0 1.5rem;
    }
  }

  .poster {
    flex: none;
    width: 8.5rem;
    height: 12.75rem;
    margin: 1.4375rem;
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
    padding: 1.75rem 0 1.75rem 0.5rem;
  }

  .summary {
    max-width: 64rem;
    margin: 0;
    font-size: var(--type-caption);
    line-height: 1.4;
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .facts {
    margin-top: auto;
    font-size: var(--type-caption);
    font-weight: 500;
    color: var(--white);
  }

  .actions {
    align-self: center;
    display: flex;
    flex-direction: column;
    gap: var(--s16);
    margin: 0 2.5rem;
  }

  .actions .btn {
    min-width: 21rem;
    min-height: 4.4rem;
  }

  .chapters {
    display: flex;
    gap: var(--s24);
    padding: 1.25rem;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .chapter {
    position: relative;
    isolation: isolate;
    overflow: hidden;
    flex: none;
    width: 20rem;
    height: 100%;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    gap: 2px;
    padding: 0.875rem 1rem;
    border-radius: 1.5rem;
    background: var(--glass-well);
    font-size: var(--type-caption);
    text-align: left;
    color: var(--white);
  }

  .chapter:focus-visible {
    outline: var(--focus-ring) solid var(--white);
    outline-offset: 0.25rem;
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
    background: linear-gradient(transparent 40%, rgb(0 0 0 / 0.72));
  }

  .chapter .now {
    font-size: 1.25rem;
    font-weight: 600;
  }

  .choices {
    flex: 1;
    min-width: 0;
    display: grid;
    grid-template-columns: 22.5rem minmax(0, 1fr);
    align-content: center;
    align-items: center;
    row-gap: 0.75rem;
    padding: 0 2.5rem;
    font-size: var(--type-caption);
    color: var(--text-secondary);
  }

  .opts {
    display: flex;
    gap: var(--s8);
  }

  .opt {
    height: 3.75rem;
    padding: 0 1.375rem;
    font-size: 1.375rem;
    color: var(--text);
  }

  .stats {
    flex: 1;
    min-width: 0;
    align-self: center;
    display: grid;
    grid-auto-flow: column;
    grid-template-rows: repeat(4, 3rem);
    grid-template-columns: repeat(3, minmax(0, 1fr));
    column-gap: 3.5rem;
    margin: 0;
    padding: 0 2.5rem;
  }

  .stats div {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--s16);
    min-width: 0;
  }

  .stats dt {
    font-size: 1.375rem;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .stats dd {
    margin: 0;
    font-size: 1.375rem;
    color: var(--white);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .skip-pill {
    flex: none;
    background: var(--glass);
    backdrop-filter: var(--glass-blur);
    -webkit-backdrop-filter: var(--glass-blur);
    box-shadow: var(--glass-edge);
  }

  .ask {
    align-items: center;
    gap: var(--s16);
    padding: 1rem 2.5rem;
  }

  .ask-words {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    font-size: var(--type-caption);
    color: var(--text-secondary);
  }

  .ask-words strong {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .ask-glyph {
    padding: 1rem 1.5rem;
  }

  .ask-glyph svg {
    width: 1.75rem;
    height: 1.75rem;
    fill: currentColor;
  }

  .ask-glyph svg.down {
    rotate: 180deg;
  }

  .upnext-card {
    flex: none;
    max-width: min(32rem, 100%);
    padding: 1.5rem;
    display: flex;
    flex-direction: column;
    gap: 0.625rem;
  }

  .upnext-actions {
    display: flex;
    gap: var(--s8);
    margin-top: var(--s8);
  }

  .failure {
    position: absolute;
    z-index: 25;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: max-content;
    max-width: min(62.5rem, 100% - 2 * var(--gutter));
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
    gap: 1.25rem;
    padding-top: var(--s16);
  }

  .failure .btn {
    font-size: var(--type-body);
  }

  .status-pill {
    position: absolute;
    top: 4.5rem;
    left: 50%;
    transform: translateX(-50%);
    z-index: 19;
    padding: 0.5rem 1.25rem;
    border-radius: var(--radius-pill);
    font-size: 1.25rem;
    white-space: nowrap;
    color: var(--white);
    pointer-events: none;
  }

  /* tablets and phones on their side: the tabs over the bar, the tags beside the time */
  @media (max-width: 1199px) {
    .player-root {
      --foot: max(2.5rem, env(safe-area-inset-bottom));
      --under: 18rem;
    }

    .top {
      top: 2.5rem;
    }

    .top .exit {
      order: 0;
      margin: 0;
      opacity: 1;
      pointer-events: auto;
    }

    .clock {
      margin-left: auto;
    }

    .panel {
      grid-template:
        'head head tabs' auto
        'bar bar bar' auto
        'left play right' auto / minmax(0, 1fr) auto minmax(0, 1fr);
      padding: 1.75rem 2.25rem 1.5rem;
    }

    .heading {
      grid-column: 1 / 3;
      min-height: 4.4rem;
      justify-content: center;
    }

    .pills {
      grid-area: tabs;
      justify-self: end;
      margin: 0 -1rem 0 0;
    }

    .tags {
      grid-area: left;
      align-self: center;
      justify-self: start;
      gap: 0.375rem;
      margin-left: 9.5rem;
    }

    .round,
    .pill-tab,
    .opt {
      height: 4.4rem;
    }

    .round {
      width: 4.4rem;
    }

    .player-root .btn {
      min-height: 4.4rem;
    }

    .scrubber-wrap {
      margin: 2rem 0;
    }

    .scrubber {
      height: 4.4rem;
    }

    .scrubber::-webkit-slider-thumb {
      width: 1.75rem;
      height: 1.75rem;
      border-radius: 50%;
      box-shadow: 0 0.125rem 0.5rem rgb(0 0 0 / 0.4);
    }

    .choices {
      grid-template-columns: 14rem minmax(0, 1fr);
    }

    .actions {
      margin: 0 1.75rem;
    }

    .actions .btn {
      min-width: 17rem;
    }

    .stats {
      column-gap: 2rem;
      padding: 0 1.75rem;
    }
  }

  @media (max-width: 600px) {
    .player-root {
      --under: 30rem;
    }

    .player-root.asking {
      --under: 12.5rem;
    }

    .top {
      gap: var(--s16);
    }

    .top :global(.logo) {
      width: 16rem;
    }

    .top :global(.title) {
      font-size: 2.25rem;
    }

    .panel {
      grid-template:
        'head tools' auto
        'tags tags' auto
        'bar bar' auto
        'time time' auto
        'play play' auto
        'tabs tabs' auto / minmax(0, 1fr) auto;
      padding: 1.5rem 1.75rem 1rem;
    }

    .heading {
      grid-column: 1;
    }

    .tools {
      grid-area: tools;
      margin: 0 0 0 var(--s16);
    }

    .scrubber-wrap {
      margin: 1.75rem 0 1.25rem;
    }

    .time-now,
    .time-end {
      grid-area: time;
    }

    .tags {
      grid-area: tags;
      margin: 0.75rem 0 0;
    }

    .transport {
      grid-area: play;
      justify-self: center;
      gap: 2.5rem;
      margin: 0.5rem 0 1rem;
    }

    .transport .toggle {
      width: 6.75rem;
      height: 6.75rem;
    }

    .pills {
      justify-self: stretch;
      justify-content: space-between;
      margin: 0 -0.75rem;
    }

    .pill-tab {
      padding: 0 1rem;
      font-size: 1.4rem;
    }

    .band {
      flex-wrap: wrap;
      align-content: flex-start;
    }

    .poster {
      margin: 1.75rem 1.5rem 1.75rem 1.75rem;
    }

    .info {
      height: 16.25rem;
      padding: 1.75rem 1.75rem 1.75rem 0;
    }

    .summary {
      -webkit-line-clamp: 3;
      line-clamp: 3;
    }

    .facts {
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    .actions {
      width: 100%;
    }

    .chapters {
      flex-wrap: wrap;
      gap: var(--s16);
      height: 100%;
      overflow: hidden auto;
    }

    .chapter {
      width: calc(50% - 0.5rem);
      height: 12rem;
    }

    .choices {
      grid-template-columns: minmax(0, 1fr);
      padding: 1.75rem 1.75rem 0;
    }

    .choices .opts {
      margin-bottom: var(--s8);
      overflow-x: auto;
      scrollbar-width: none;
    }

    .stats {
      height: 100%;
      grid-auto-flow: row;
      grid-template: none / minmax(0, 1fr);
      grid-auto-rows: 3rem;
      overflow-y: auto;
      padding: 1.5rem 1.75rem;
    }

    .ask {
      flex-wrap: wrap;
      justify-content: flex-end;
      align-content: center;
      padding: 1.5rem 1.75rem;
    }

    .ask-words {
      flex: 0 0 100%;
    }

    .status-pill {
      top: 9rem;
      font-size: 1.4rem;
    }
  }

  /* no height for both: an open tab or menu stands in the panel's place */
  @media (max-height: 500px), (max-width: 600px) and (max-height: 700px) {
    .player-root {
      --foot: max(1.6rem, env(safe-area-inset-bottom));
    }

    .top {
      top: 1.6rem;
    }

    .hud.replaced .panel {
      display: none;
    }

    .hud.replaced .foot {
      top: 1.6rem;
      translate: none;
    }
  }
</style>
