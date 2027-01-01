<script lang="ts">
  import { api } from '../lib/api.ts';
  import { findCredits } from '../lib/credits.ts';
  import { moveSpatialFocus, type Direction } from '../lib/focus.ts';
  import { formatDuration, formatEpisodeHeading, formatTimecode, languageName, trackNames } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import { SLIDES, levels, slideOf } from '../lib/levels.ts';
  import { picture } from '../lib/picture.ts';
  import { playerPrefs, savePlayerPrefs } from '../lib/playerPrefs.svelte.ts';
  import { COAST_MS, swipe } from '../lib/swipe.ts';
  import { spoilers, still } from '../lib/spoilers.svelte.ts';
  import {
    PLAYBACK_SPEEDS,
    SUBTITLE_OFFSET_STEP,
    ZOOM_MODES,
    applyCueTimingOffset,
    clampSubtitleOffset,
    computeBufferedAhead,
    forcedTrack,
    formatSubtitleOffset,
    isForced,
    matchPreferredTrack,
    normalizeLangCode,
    trackKeys,
    SUBTITLE_SIZES,
    SUBTITLE_STYLES,
    type CueLike,
    type PlayerPrefs,
    type ZoomMode,
  } from '../lib/prefs.ts';
  import type { ApiVerdict, EpisodeRef, Lang, PlayResponse, SkipMark, TitleItem } from '../lib/types.ts';
  import { tick, untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import Menu, { type MenuItem } from '../components/Menu.svelte';
  import Logo from '../components/Logo.svelte';
  import ScrubPreview from '../components/ScrubPreview.svelte';
  import NextEpisode from '../components/NextEpisode.svelte';
  import Icon, { type IconName } from '../components/Icon.svelte';
  import Status, { sayLevel, type Said } from '../components/Status.svelte';
  import Wait from '../components/Wait.svelte';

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
    /** Called once a stop is answered: the host asks its sources nothing while a film plays. */
    onStopped: () => void;
    /** Handed the stop's answer, whose ticket is the count the taste it kicked lands at. */
    onClose: (stopped: Promise<{ ticket?: number }>) => void;
  }

  let { lang, session, jitless, onPlayNext, onRetry, onStopped, onClose }: Props = $props();

  let videoEl = $state<VideoWithTracks | null>(null);
  let containerEl = $state<HTMLDivElement | null>(null);
  let panelEl = $state<HTMLDivElement | null>(null);
  let panelHeight = $state(0);

  let playing = $state(false);
  // a pause the viewer made, marked beside the time played as tvOS does; not a film still loading or ended
  let paused = $state(false);
  // the film has no picture to go on with: as it opens, after a seek, or a source too slow
  let waiting = $state(true);
  // both 0 until the film opens
  let currentTime = $state(0);
  let duration = $state(0);
  let hudVisible = $state(true);
  // tvOS's remote on a playing film: a press skips 10 s, a hold scans faster every 8 ticks of 250 ms; a run lands as
  // one seek once the presses settle. The mark beside the time says which (speed 0 a skip); from a hidden overlay
  // the bar comes alone.
  const SCAN_STEPS = [15, 30, 60];
  let scrub = $state<number | null>(null);
  let mark = $state<{ back: boolean; speed: number } | null>(null);
  let barOnly = $state(false);
  // tvOS's question over the credits: another episode, else the verdict on a film nobody judged, then the proposal
  // for after it. Asked once, as the credits begin; an episode sent back to its credits goes on from its end.
  let asking = $state<'next' | 'verdict' | TitleItem | null>(null);
  // the next episode starts without an answer after a wait, until the hour the evenings usually end; null while that is read
  let nextWaits = $state<boolean | null>(null);
  let usualEnd = $state<number | null>(null);
  let nextAskedAt = $state(0);
  // how long it is waited for, in seconds
  const NEXT_WAIT = 10;
  let asked = false;
  const VERDICTS = [
    ['up', 'detail.like'],
    ['down', 'detail.dislike'],
  ] as const;
  let ended = $state(false);
  // a slide along the bar, as tvOS's: the film holds while the needle follows the finger, until a press lands it
  let sliding = false;
  let resumes = false;
  let slidAt = -Infinity;
  // the slide under the thumb, until a press ends it: how far it went, and has to before the film holds. One begun on a
  // hidden overlay shows it at once, and moves the film only as a real swipe: a brush of the remote moves nothing
  let slides: { by: number; needs: number } | null = null;
  const BRUSH = 0.08;
  const pace = swipe();
  // the frame of a needle that moves by itself, coasting or on its way back
  let gliding = 0;
  // what the end of a glide owes, paid at once by a finger that stops it
  let owed: (() => void) | undefined;
  let preview = $state<ScrubPreview>();
  // the picture under the needle grown over the film, until the film shows the same
  let landingEl = $state<HTMLCanvasElement | null>(null);
  let landing = $state(false);
  let settleTimer: number | null = null;
  let holdTimer: number | null = null;
  const SIZE_NAMES = { small: 'player.sizeSmall', medium: 'player.sizeMedium', large: 'player.sizeLarge' } as const;
  const STYLE_NAMES = { outline: 'player.styleOutline', scrim: 'player.styleScrim', glass: 'player.styleGlass' } as const;
  // the bubble over a button: which list it holds, and whether it is open
  const MENU_NAMES = { language: 'player.audio', display: 'player.display', speed: 'player.speed', sleep: 'player.sleep' } as const;
  type MenuName = keyof typeof MENU_NAMES;
  let menu = $state<Menu>();
  let menuName = $state<MenuName>('speed');
  let menuShown = $state(false);
  let menuFrom: HTMLElement;
  // a phone held upright: the film at the top, everything else under it and always there
  const upright = new MediaQuery('max-width: 600px');
  let barEl = $state<HTMLInputElement | null>(null);
  // minutes until the film pauses; 0 off, -1 at the end of this film
  const SLEEP_CHOICES = [0, 30, 60, 90, -1];
  // seconds the subtitles come later; the keys go by tenths
  const OFFSET_CHOICES = [-2, -1, -0.5, 0, 0.5, 1, 2];
  let sleep = $state(0);
  let sleepTimer: number | null = null;
  // the hour the film pauses, in ms
  let stopAt = $state<number | null>(null);
  let playError = $state('');
  let playErrorDetail = $state('');
  let failEl = $state<HTMLDivElement | null>(null);
  let status = $state<Said | null>(null);
  const level = levels(() => videoEl, (way, at) => showStatus(sayLevel(lang, way, at)));

  let { subtitleSize, subtitleStyle, zoomMode, playbackSpeed, figures } = $derived(playerPrefs);
  // how far the wait for the next episode has gone, 1 at its end
  let nextGone = $derived(Math.max(0, (currentTime - nextAskedAt) / (NEXT_WAIT * playbackSpeed)));
  // upright they are a part of the page, which does not move as the controls leave
  let figuresShown = $derived(figures && !playError && (hudVisible || upright.current));
  let preferredAudioLang = $derived(session.preferred_audio_lang ?? '');
  // the subtitles the host remembers, until others are chosen here; empty, the file's own default shows
  let wantedSubtitle = $derived(session.preferred_subtitle_lang ?? '');

  let subtitleOffset = $state(0);
  const cueOriginals = new WeakMap<CueLike, CueLike>();

  // Track snapshots synced from HTMLVideoElement events
  let audioTracks = $state<{ index: number; label: string; language: string; enabled: boolean }[]>([]);
  let textTracks = $state<{ index: number; label: string; language: string; showing: boolean }[]>([]);

  // Sampled only while the figures are shown.
  let totalFrames = $state(0);
  let droppedFrames = $state(0);
  let videoWidth = $state(0);
  let videoHeight = $state(0);
  let bufferAheadSecs = $state(0);
  let streamBytes = $state(0);
  let streamMBps = $state<number | null>(null);

  let hideHudTimer: number | null = null;
  let statusTimer: number | null = null;
  let lastReportedWall = 0;
  let stopped: Promise<{ ticket?: number }> | null = null;
  let autoAudioApplied = false;
  let trailerTold = false;

  let trailer = $derived(session.file_id === null);
  let mediaSrc = $derived(api.mediaUrl(session));
  let sidecarSubtitles = $derived(session.subtitles ?? []);
  // an episode reads "S02E05 - Its name" from the host: its name heads the bar, its place under it
  let heading = $derived.by(() => {
    const [, season, episode, name] = /^S(\d+)E(\d+)(?: - (.+))?$/.exec(session.subtitle ?? '') ?? [];
    const kind = trailer ? translate(lang, 'detail.trailer') : '';
    if (!season) return { title: session.subtitle || session.title, place: kind, season: null };
    const place = translate(lang, 'home.episodeLong', { season: Number(season), episode: Number(episode) });
    return { ...(name ? { title: name, place } : { title: place, place: '' }), season: Number(season) };
  });
  let hears = $derived(audioTracks.find((t) => t.enabled)?.language ?? '');
  // foreign passages, in the language heard: on whenever no other subtitles are
  let forced = $derived(textTracks[forcedTrack(textTracks, hears)]);
  let shownSubtitle = $derived(textTracks.find((t) => t.showing && t !== forced));
  let languageLabel = $derived.by(() => {
    const [voice, language] = [hears, shownSubtitle?.language ?? ''].map((code) => languageName(normalizeLangCode(code), lang));
    const said = voice ? voice[0].toUpperCase() + voice.slice(1) : translate(lang, 'player.noTracks');
    if (!shownSubtitle) return said;
    return translate(lang, language ? 'player.subtitledIn' : 'player.withSubtitles', { voice: said, language });
  });

  // the two episodes after this one, asked for by the upright phone alone
  let following = $state.raw<EpisodeRef[]>([]);
  $effect(() => {
    const next = session.next_episode;
    following = next ? [next] : [];
    if (!upright.current || !next) return;
    let live = true;
    void api
      .episodes(session.title_id)
      .then(({ episodes }) => {
        const at = episodes.findIndex((e) => e.file_id === next.file_id);
        if (live && at !== -1) following = episodes.slice(at, at + 2);
      })
      .catch(() => {});
    return () => (live = false);
  });

  // the file's intro, recap and credits; null until the host has answered
  let marks = $state.raw<SkipMark[] | null>(null);
  $effect.pre(() => {
    const file = session.file_id;
    marks = null;
    if (file === null) return;
    let live = true;
    const know = (found: SkipMark[]) => live && (marks = found);
    api.skipMarks(file).then(know, () => know([]));
    return () => (live = false);
  });
  let activeSkip = $derived(marks?.find((m) => currentTime >= m.start_secs && currentTime < m.end_secs) ?? null);
  let creditsAt = $derived(marks?.find((m) => m.kind === 'credits')?.start_secs);

  // credits nothing has timed are looked for in the pictures, once half of the film has played
  let late = $derived(duration >= 120 && currentTime > duration / 2);
  let sought: number | null = null;
  $effect(() => {
    const [file, v, src] = [session.file_id, videoEl, mediaSrc];
    if (!late || !marks || creditsAt !== undefined || file === null || file === sought || !v) return;
    const stop = new AbortController();
    // the film's own reads come first
    async function turn() {
      while (!stop.signal.aborted && computeBufferedAhead(v!.buffered, v!.currentTime) < Math.min(10, v!.duration - v!.currentTime - 1))
        await new Promise((resolve) => setTimeout(resolve, 1000));
      stop.signal.throwIfAborted();
    }
    const end = untrack(() => duration);
    // a film's roll runs minutes, an episode's rarely more than one
    const span = session.subtitle !== null ? Math.min(end * 0.2, 360) : Math.min(end * 0.25, 900);
    const lines = async (picture: Blob) => (await api.textLines(picture)).lines;
    findCredits(src, end - span, end - 1, { lines, turn }).then(
      (start) => {
        if (stop.signal.aborted) return;
        sought = file;
        if (start === null) return;
        marks = [...(marks ?? []), { kind: 'credits', start_secs: start, end_secs: end }];
        void api.creditsSeen(file, start, end).catch(() => {});
      },
      () => {},
    );
    return () => stop.abort();
  });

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
    if (playing && !menuShown && !asking) {
      hideHudTimer = window.setTimeout(() => {
        hudVisible = false;
        hideHudTimer = null;
        barOnly = false;
        if (scrub === null) mark = null;
      }, 3200);
    }
  }

  // the last pointer was a finger: it shows and hides the controls, where a mouse pauses
  let touch = false;
  // a finger can touch the screen, or a mouse was used, so the way out is drawn; a remote has its own
  let pointed = $state(window.matchMedia('(any-pointer: coarse)').matches);
  let lastTap = { at: -Infinity, side: 0 };
  let tapTimer: number | null = null;
  // the seconds a run of taps at a side adds up to, drawn over that side until it rests
  let leap = $state<{ back: boolean; secs: number } | null>(null);

  function onPointer(e: PointerEvent) {
    touch = e.pointerType !== 'mouse';
    pointed = true;
    if (!touch) barOnly = false;
    if (!touch || hudVisible) bumpHud();
  }

  // a finger sliding on the picture: across moves in the film, up and down the light on the left, the sound on the right
  // or on the bar, whose needle follows it by itself
  let grip: { from: number; x: number; y: number; at: number; way: ReturnType<typeof slideOf> | 'bar' } | null = null;

  function press(e: PointerEvent) {
    onPointer(e);
    // a second finger leaves the first one its slide
    if (!e.isPrimary) return;
    grip = null;
    const onBar = e.target === barEl;
    if (!(onBar || (touch && e.target === videoEl && !upright.current && !asking && !playError))) return;
    grip = { from: e.clientX, x: e.clientX, y: e.clientY, at: e.timeStamp, way: onBar ? 'bar' : null };
  }

  function drag(e: PointerEvent) {
    onPointer(e);
    if (!grip || grip.way === 'bar' || !e.isPrimary) return;
    const [dx, dy, ms] = [e.clientX - grip.x, e.clientY - grip.y, e.timeStamp - grip.at];
    if (!grip.way) {
      grip.way = slideOf(grip.x, dx, dy);
      if (!grip.way) return;
      if (grip.way === 'across' && duration > 0) holdFilm();
    }
    Object.assign(grip, { x: e.clientX, y: e.clientY, at: e.timeStamp });
    if (grip.way !== 'across') level.slide(grip.way, dy);
    else if (sliding) {
      if (!hudVisible) barOnly = true;
      bumpHud();
      // back where it came down, the finger leaves the film where it was
      if (Math.abs(e.clientX - grip.from) < SLIDES) scrub = null;
      else slideBy(dx, ms);
    }
  }

  function release(lands: boolean) {
    if ((grip?.way === 'across' || grip?.way === 'bar') && sliding) {
      if (lands) commitScrub(resumes);
      else dropScrub();
    }
    grip = null;
  }

  const calm = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  let pinch = { at: -Infinity, by: 0 };

  function wheel(e: WheelEvent) {
    if (!e.ctrlKey) {
      // a wheel says no beginning: a pause between two events is one
      if (e.timeStamp - slidAt > 200) startSlide(holdTimer !== null);
      return slide(e, -e.deltaX, -e.deltaY);
    }
    e.preventDefault();
    pinch = { at: e.timeStamp, by: e.deltaY + (e.timeStamp - pinch.at > 200 ? 0 : pinch.by) };
    const mode = pinch.by < 0 ? 'fill' : 'fit';
    if (Math.abs(pinch.by) > 15 && zoomMode !== mode) setZoomMode(mode);
  }

  function clickPicture(e: MouseEvent) {
    if (asking === 'next') return seeCredits();
    if (!touch) return togglePlay();
    if (playError) return;
    const third = Math.floor((e.clientX / window.innerWidth) * 3) - 1;
    const again = third !== 0 && third === lastTap.side && e.timeStamp - lastTap.at < 300;
    lastTap = { at: e.timeStamp, side: third };
    if (tapTimer !== null) window.clearTimeout(tapTimer);
    tapTimer = null;
    if (again) {
      const [back, from] = [third < 0, shownTime];
      tap(back);
      // less than ten seconds at an end of the film, and none past it
      const moved = Math.round(Math.abs(shownTime - from));
      if (moved > 0) leap = { back, secs: (leap?.back === back ? leap.secs : 0) + moved };
    }
    // at the sides a second tap may follow
    else if (third !== 0) tapTimer = window.setTimeout(toggleHud, 300);
    else toggleHud();
  }

  function toggleHud() {
    tapTimer = null;
    if (hudVisible && !barOnly) return resetHud(false);
    barOnly = false;
    bumpHud();
  }

  // one press of left or right on a playing film; a paused film moves at once
  function tap(back: boolean) {
    if (holdTimer !== null) return;
    if (sliding) return moveScrub(back ? -10 : 10);
    slides = null;
    if (!playing) return seekBy(back ? -10 : 10);
    if (!hudVisible) barOnly = true;
    bumpHud();
    mark = { back, speed: 0 };
    moveScrub(back ? -10 : 10);
    if (settleTimer !== null) window.clearTimeout(settleTimer);
    settleTimer = window.setTimeout(() => {
      // the slide begun since the press outlives the landing
      const begun = slides;
      commitScrub();
      slides = begun;
    }, 300);
  }

  function hold(back: boolean) {
    if (holdTimer !== null) return;
    if (settleTimer !== null) window.clearTimeout(settleTimer);
    settleTimer = null;
    slides = null;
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

  // however it ends, a film held under it goes on, before any seek
  function cancelScrub() {
    if (sliding && resumes) void videoEl?.play().catch(() => {});
    slides = null;
    cancelAnimationFrame(gliding);
    owed = undefined;
    if (settleTimer !== null) window.clearTimeout(settleTimer);
    if (holdTimer !== null) {
      window.clearInterval(holdTimer);
      mark = null;
    }
    settleTimer = holdTimer = null;
    scrub = null;
    sliding = false;
  }

  // one that starts under a press is the thumb's drift
  function startSlide(pressed: boolean) {
    // as a finger put down on something that scrolls
    cancelAnimationFrame(gliding);
    owed?.();
    slides = pressed ? null : { by: 0, needs: hudVisible ? 0 : BRUSH * window.innerWidth };
  }

  function slide(e: Event, dx: number, dy: number) {
    const active = document.activeElement;
    const onBar = active === barEl || !containerEl?.contains(active);
    // upright the page scrolls, and no remote is there to land the film
    if (upright.current || !onBar || asking || playError || duration <= 0) return;
    if (!sliding && Math.abs(dx) <= Math.abs(dy)) return;
    e.preventDefault();
    const since = e.timeStamp - slidAt;
    slidAt = e.timeStamp;
    if (!slides) return;
    bumpHud();
    slides.by += dx;
    if (!sliding) {
      if (Math.abs(slides.by) < slides.needs) return;
      barOnly = slides.needs > 0;
      holdFilm();
    }
    slideBy(dx, since);
  }

  // the needle goes on at the speed the finger leaves it, and rather stops on a place that has a name
  function coast(ms: number) {
    const left = pace.lift(ms);
    if (!sliding || !slides || Math.abs(left) < 1) return;
    const to = shownTime + left;
    const near = places.map((p) => p.at).filter((at) => Math.abs(at - to) < Math.min(20, Math.abs(left) / 4));
    glide(near.sort((a, b) => Math.abs(a - to) - Math.abs(b - to))[0] ?? Math.max(0, Math.min(duration, to)), COAST_MS);
  }

  function glide(to: number, ms: number, then?: () => void) {
    cancelAnimationFrame(gliding);
    owed = then;
    const from = shownTime;
    const start = performance.now();
    const step = (now: number) => {
      const left = calm ? 0 : 1 - Math.max(0, Math.min(1, (now - start) / ms));
      scrub = to + (from - to) * left ** 3;
      if (left > 0) gliding = requestAnimationFrame(step);
      else owed?.();
    };
    step(start);
  }

  function holdFilm() {
    // a skip that settles lands first
    const begun = slides;
    commitScrub();
    slides = begun;
    mark = null;
    sliding = true;
    resumes = playing;
    videoEl?.pause();
  }

  function slideBy(by: number, ms: number) {
    moveScrub(pace.move(by, ms));
  }

  function moveScrub(delta: number) {
    cancelAnimationFrame(gliding);
    owed = undefined;
    const max = Number.isFinite(videoEl?.duration) ? (videoEl?.duration ?? 0) : duration;
    // not open yet
    if (max <= 0) return;
    scrub = Math.max(0, Math.min(max, (scrub ?? currentTime) + delta));
  }

  // nothing was sought yet: the film goes on where it was
  function dropScrub() {
    cancelScrub();
    mark = null;
  }

  function commitScrub(plays = sliding) {
    if (scrub === null) return dropScrub();
    land();
    // before the seek: landing on its end, a film that plays ends, and a paused one starts over
    if (plays) void videoEl?.play().catch(() => {});
    seekTo(scrub);
  }

  // the picture chosen grows to the whole screen, and stands for the film while that is sought
  function land() {
    const from = preview?.picture();
    if (!from || !landingEl || upright.current) return;
    const { x, y, width, height } = from.getBoundingClientRect();
    Object.assign(landingEl, { width: from.width, height: from.height });
    landingEl.getContext('2d')?.drawImage(from, 0, 0);
    landing = true;
    if (calm) return;
    const small = `translate(${x}px, ${y}px) scale(${width / window.innerWidth}, ${height / window.innerHeight})`;
    landingEl.animate([{ transform: small }, { transform: 'none' }], { duration: 420, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' });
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

  // subtitles at the foot of the picture rise over the controls while these show
  const atFoot = new WeakSet<TextTrackCue>();
  $effect(() => {
    void subtitleSize;
    const shown = textTracks.find((t) => t.showing);
    const track = shown && videoEl?.textTracks[shown.index];
    if (!track) return;
    const line = hudVisible && asking !== 'next' ? lineOverControls() : 'auto';
    const place = () => {
      for (const cue of [...(track.activeCues ?? [])] as VTTCue[]) {
        if (cue.line === 'auto') atFoot.add(cue);
        if (atFoot.has(cue)) cue.line = line;
      }
    };
    place();
    track.addEventListener('cuechange', place);
    return () => track.removeEventListener('cuechange', place);
  });

  function lineOverControls(): number | 'auto' {
    if (!videoEl || !panelEl) return 'auto';
    const video = videoEl.getBoundingClientRect();
    const covered = video.bottom - panelEl.getBoundingClientRect().top;
    // its lines are 1.35 of its size (::cue)
    const lineHeight = parseFloat(getComputedStyle(videoEl).fontSize) * 1.35;
    return covered > 0 ? -1 - Math.ceil(covered / lineHeight) : 'auto';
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
          label: track.label,
          language: track.language || '',
          enabled: track.enabled,
        });
      }
      audioTracks = list;
    } else {
      audioTracks = [];
    }

    const tt = v.textTracks;
    textTracks = [...tt].flatMap((track, index) =>
      track.kind === 'subtitles' || track.kind === 'captions'
        ? [{ index, label: track.label, language: track.language || '', showing: track.mode === 'showing' }]
        : [],
    );

    if (at && at.length > 0) {
      const match = autoAudioApplied ? -1 : matchPreferredTrack(audioTracks, preferredAudioLang);
      if (match !== -1) enableAudio(at, match);
      audioTracks = audioTracks.map((item) => ({ ...item, enabled: at[item.index]?.enabled ?? item.enabled }));
    }
    showSubtitle(tt);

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

  function showStatus(shown: typeof status, stays = false) {
    status = shown;
    if (statusTimer !== null) window.clearTimeout(statusTimer);
    statusTimer = stays
      ? null
      : window.setTimeout(() => {
          status = null;
          statusTimer = null;
        }, 1800);
  }

  function reportProgress(state: 'playing' | 'paused' | 'stopped', force = false) {
    if (session.file_id === null) return;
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
    sendUnsaved();
    void api.reportWatch(session.session_id, session.file_id, pos, dur, state).catch(() => {});
  }

  // sent once, its answer kept for the way out
  function sendStopOnce(of = session): Promise<{ ticket?: number }> {
    if (stopped) return stopped;
    sendUnsaved();
    const v = videoEl;
    const pos = v && v.readyState >= 1 ? v.currentTime : NaN;
    const dur =
      v && Number.isFinite(v.duration) && v.duration > 0
        ? v.duration
        : of.duration_ms / 1000;
    stopped = api
      .stop({
        sessionId: of.session_id,
        fileId: of.file_id ?? undefined,
        positionSecs: Number.isFinite(pos) ? pos : undefined,
        durationSecs: dur > 0 ? dur : undefined,
      })
      .catch(() => ({}));
    void stopped.then(onStopped);
    return stopped;
  }

  function exitPlayer() {
    onClose(sendStopOnce());
  }

  function togglePlay() {
    if (playError) return;
    if (sliding) return commitScrub();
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

  function setSubtitleOffset(seconds: number) {
    subtitleOffset = clampSubtitleOffset(seconds);
    applyOffsetToTextTracks();
    showStatus({ text: translate(lang, 'player.subtitleSyncToast', { offset: formatSubtitleOffset(subtitleOffset, lang) }) });
    bumpHud();
  }

  function setPref(patch: Partial<PlayerPrefs>) {
    savePlayerPrefs(patch);
    bumpHud();
  }

  function setPlaybackSpeed(speed: number) {
    if (videoEl) {
      videoEl.playbackRate = speed;
    }
    setPref({ playbackSpeed: speed });
  }

  function setZoomMode(mode: ZoomMode) {
    showStatus({ text: translate(lang, 'player.zoomToast', { mode: zoomLabel(mode) }) });
    setPref({ zoomMode: mode });
  }

  function toggleMute() {
    level.mute();
    bumpHud();
  }

  function cycleSubtitles() {
    syncTracks();
    // past the last one, none
    const full = textTracks.filter((t) => !isForced(t));
    const next = full.findIndex((t) => t.showing) + 1;
    if (full.length > 0) selectSubtitle(full[next]?.index ?? null);
    showStatus({ text: `${translate(lang, 'player.subtitles')}: ${trackNames(full, lang)[next] ?? translate(lang, 'player.subtitlesOff')}` });
    bumpHud();
  }

  function cycleAudio() {
    syncTracks();
    if (audioTracks.length === 0) return;
    const next = (audioTracks.findIndex((t) => t.enabled) + 1) % audioTracks.length;
    selectAudio(audioTracks[next].index);
    showStatus({ text: `${translate(lang, 'player.spoken')}: ${trackNames(audioTracks, lang)[next]}` });
    bumpHud();
  }

  function toggleFullscreen() {
    const el = containerEl;
    if (!el) return;
    if (document.fullscreenElement) {
      void document.exitFullscreen().catch(() => {});
    } else if (typeof el.requestFullscreen === 'function') {
      // a phone held upright turns the film on its side, where the system lets a page ask
      const lock = (screen.orientation as unknown as { lock?: (to: string) => Promise<void> }).lock;
      void el
        .requestFullscreen()
        .then(() => (upright.current ? lock?.call(screen.orientation, 'landscape') : undefined))
        .catch(() => {});
    } else {
      // an iPhone gives the whole screen to a video alone
      (videoEl as unknown as { webkitEnterFullscreen?: () => void } | null)?.webkitEnterFullscreen?.();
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
    const audio = normalizeLangCode(tracks[index].language);
    if (audio) remember({ audio });
    syncTracks();
  }

  // what is chosen is the title's own, and from a film its language the general one: the host sees to it.
  // One it did not take waits here for the next report of the playback
  let unsaved: { audio?: string; subtitle?: string } | null = null;
  function remember(choice: { audio?: string; subtitle?: string }) {
    if (trailer) return;
    unsaved = { ...unsaved, ...choice };
    sendUnsaved();
  }

  function sendUnsaved() {
    const sent = unsaved;
    if (!sent) return;
    void api.setLanguage(session.title_id, sent).then(
      () => {
        if (unsaved === sent) unsaved = null;
      },
      () => {},
    );
  }

  function openMenu(name: MenuName, from: HTMLElement) {
    menuName = name;
    menuFrom = from;
    void tick().then(() => menu?.open(from));
  }

  // an open bubble holds the controls
  $effect(() => {
    void menuShown;
    untrack(bumpHud);
  });

  function setSleep(minutes: number) {
    sleep = minutes;
    if (sleepTimer !== null) window.clearTimeout(sleepTimer);
    sleepTimer = stopAt = null;
    if (minutes <= 0) return;
    stopAt = Date.now() + minutes * 60_000;
    sleepTimer = window.setTimeout(() => {
      sleep = 0;
      sleepTimer = stopAt = null;
      if (!(sliding ? resumes : playing)) return;
      resumes = false;
      videoEl?.pause();
      showStatus({ text: translate(lang, 'player.sleepDone') }, true);
    }, minutes * 60_000);
  }

  interface Action {
    icon: IconName;
    label: string;
    value?: string;
    menu?: MenuName;
    act: (from: HTMLElement) => void;
  }
  const opens = (name: MenuName) => ({ menu: name, act: (from: HTMLElement) => openMenu(name, from) });
  let actions = $derived.by((): Action[] => [
    { icon: 'moon', label: translate(lang, MENU_NAMES.sleep), value: sleepLabel(sleep), ...opens('sleep') },
    { icon: 'speed', label: translate(lang, MENU_NAMES.speed), value: speedLabel(playbackSpeed), ...opens('speed') },
    { icon: 'bubble', label: translate(lang, MENU_NAMES.language), value: languageLabel, ...opens('language') },
  ]);

  function speedLabel(speed: number): string {
    return `${speed.toLocaleString(lang)}x`;
  }

  function sleepLabel(minutes: number): string {
    if (minutes > 0) return translate(lang, 'fmt.minutes', { m: minutes });
    return translate(lang, minutes === 0 ? 'player.sleepNever' : 'player.sleepAtEnd');
  }

  /** `tracks` in everyday words, the viewer's own language first. */
  function listed<T extends { label: string; language: string }>(tracks: T[]) {
    const names = trackNames(tracks, lang);
    const own = (t: T) => Number(normalizeLangCode(t.language) === lang);
    return tracks.map((track, i) => ({ track, name: names[i] })).sort((a, b) => own(b.track) - own(a.track));
  }

  /** One group of a bubble: every value there is, the one in use ticked. */
  function choices<T>(all: readonly T[], now: T, name: (value: T) => string, set: (value: T) => void): MenuItem[] {
    return all.map((value) => ({ label: name(value), checked: value === now, run: () => set(value) }));
  }

  let menuItems = $derived.by((): MenuItem[] => {
    if (menuName === 'speed') return choices(PLAYBACK_SPEEDS, playbackSpeed, speedLabel, setPlaybackSpeed);
    if (menuName === 'sleep') return choices(SLEEP_CHOICES, sleep, sleepLabel, setSleep);
    if (menuName === 'display') {
      const subtitles = [
        { label: translate(lang, 'player.subtitleSize') },
        ...choices(SUBTITLE_SIZES, subtitleSize, (size) => translate(lang, SIZE_NAMES[size]), (size) => setPref({ subtitleSize: size })),
        { label: translate(lang, 'player.subtitleStyle') },
        ...choices(SUBTITLE_STYLES, subtitleStyle, (style) => translate(lang, STYLE_NAMES[style]), (style) => setPref({ subtitleStyle: style })),
        { label: translate(lang, 'player.subtitleOffset') },
        ...choices(OFFSET_CHOICES, subtitleOffset, (seconds) => formatSubtitleOffset(seconds, lang), setSubtitleOffset),
      ];
      return [...(textTracks.length > 0 ? subtitles : []), { label: translate(lang, 'player.zoom') }, ...choices(ZOOM_MODES, zoomMode, zoomLabel, setZoomMode)];
    }
    const voices = listed(audioTracks);
    const texts = [
      { track: null, name: translate(lang, forced ? 'player.foreignOnly' : 'player.subtitlesOff') },
      ...listed(textTracks.filter((t) => !isForced(t))),
    ];
    return [
      { label: translate(lang, 'player.spoken') },
      ...(voices.length > 0
        ? choices(voices, voices.find((v) => v.track.enabled) ?? voices[0], (v) => v.name, (v) => selectAudio(v.track.index))
        : [{ label: translate(lang, 'player.noTracks'), checked: true, run: () => {} }]),
      { label: translate(lang, 'player.subtitles') },
      ...choices(texts, texts.find((t) => t.track?.showing) ?? texts[0], (t) => t.name, (t) => selectSubtitle(t.track?.index ?? null)),
      { label: translate(lang, 'player.display'), run: () => openMenu('display', menuFrom) },
    ];
  });

  /** Shows the wanted subtitles alone, or without any the foreign passages. */
  function showSubtitle(tracks: TextTrackList) {
    const byDefault = textTracks.find((t) => t.showing && !isForced(t));
    const wanted = textTracks[matchPreferredTrack(textTracks, wantedSubtitle)];
    const on = wantedSubtitle === 'off' ? forced : (wanted ?? byDefault ?? forced);
    for (const { index } of textTracks) {
      const mode = index === on?.index ? 'showing' : 'disabled';
      if (tracks[index].mode !== mode) tracks[index].mode = mode;
    }
    textTracks = textTracks.map((t) => ({ ...t, showing: t.index === on?.index }));
  }

  function selectSubtitle(index: number | null) {
    wantedSubtitle = trackKeys(textTracks)[textTracks.findIndex((t) => t.index === index)] ?? 'off';
    remember({ subtitle: wantedSubtitle });
    syncTracks();
  }

  function handleTrackLoad() {
    syncTracks();
    if (subtitleOffset !== 0) {
      applyOffsetToTextTracks();
    }
  }

  // a start the app asked for is kept to the millisecond; the host's resume point only when it is worth one
  function startOf(length: number): number {
    const resume = session.resume_ms > 5000 && session.resume_ms / 1000 < length - 10 ? session.resume_ms : 0;
    return (session.start_ms ?? resume) / 1000;
  }

  function handleLoadedMetadata() {
    const v = videoEl;
    if (!v) return;
    duration = Number.isFinite(v.duration) && v.duration > 0 ? v.duration : session.duration_ms / 1000;
    v.playbackRate = playbackSpeed;
    const start = startOf(duration);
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
    if (figuresShown) {
      sampleQuality();
    }
    if (asking === 'next' && nextWaits === false && nextGone >= 1) {
      // once: its pause tells the time again
      nextWaits = null;
      return playEpisode(session.next_episode!);
    }
    if (!v.paused && !v.ended) {
      reportProgress('playing', false);
    }
    if (trailer && !trailerTold && currentTime > 30) {
      trailerTold = true;
      void api.recordInterest(session.title_id, 'trailer').catch(() => {});
    }
  }

  function handlePlay() {
    playing = true;
    ended = false;
    paused = false;
    playError = '';
    // what says why it was paused
    if (statusTimer === null) status = null;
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
    if (trailer) return exitPlayer();
    reportProgress('stopped', true);
    if (session.next_episode && sleep !== -1) {
      if (!asked) void askNext();
      else if (nextWaits === false) playEpisode(session.next_episode);
      else if (nextWaits && !asking) void setAsking('next');
    } else {
      hudVisible = true;
      if (!session.next_episode && !asked) void ask();
      else if (!asking) void setAsking(null);
    }
  }

  function playEpisode(episode: EpisodeRef) {
    videoEl?.pause();
    onPlayNext(episode.title_id, episode.file_id);
  }

  // asked past the hour the evenings usually end, or landing past it, the next episode waits for a yes
  async function askNext() {
    asked = true;
    nextWaits = null;
    const id = session.session_id;
    const end = await api.evening().then((r) => r.ends_at, () => null);
    if (!asked || session.session_id !== id) return;
    usualEnd = end;
    nextAskedAt = currentTime;
    nextWaits = end !== null && Date.now() / 1000 + NEXT_WAIT >= end;
    if (ended && !nextWaits) return playEpisode(session.next_episode!);
    await setAsking('next');
  }

  // a film nobody judged is asked its verdict; one already judged, only at the end, what to watch after it
  async function ask() {
    const r = await api.detail(session.title_id).catch(() => null);
    // the end came while its credits asked, or the viewer went back
    if (asked || credits === 'before') return;
    const judged = r?.detail.verdict !== null;
    if (judged && !videoEl?.ended) return;
    asked = true;
    await setAsking(judged ? (r?.after_this ?? null) : 'verdict');
  }

  // back to the whole picture; at the end the next episode starts, or the question comes again past the usual hour
  function seeCredits() {
    if (!ended) void setAsking(null);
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

  // the question takes the remote on its first answer; once it goes, the remote goes back to the bar, or a film at
  // its end to its page
  async function setAsking(next: typeof asking) {
    if (next === null && videoEl?.ended) return exitPlayer();
    asking = next;
    leap = null;
    bumpHud();
    await tick();
    // the question that goes is still drawn as it fades
    ((asking && containerEl?.querySelector<HTMLElement>('.ask .btn, .next .btn')) || barEl)?.focus();
  }

  // the credits begin at their marked roll, else a wait before an episode's end and 5 % before a film's (40 s at
  // most); a rewind well before them takes the question back
  let credits = $derived.by(() => {
    const next = session.next_episode !== null;
    if (next ? sleep === -1 || duration <= 30 : trailer || session.subtitle !== null || !(duration > 0)) return 'none';
    const at = creditsAt ?? duration - (next ? NEXT_WAIT * playbackSpeed : Math.min(40, duration * 0.05));
    return currentTime >= at ? 'in' : currentTime < at - 5 ? 'before' : 'near';
  });
  $effect(() => {
    if (credits === 'in' && !asked) void (session.next_episode ? askNext() : ask());
    else if (credits === 'before' && asked) {
      asked = false;
      if (asking) void setAsking(null);
    }
  });

  // the panel owns the remote while it is up, Try Again under it
  async function handleError() {
    landing = false;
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

  // a session is stopped once another takes its place, while its film still says where it was: given up, the next one
  // leaves it whole
  $effect.pre(() => {
    const of = session;
    return () => void sendStopOnce(of);
  });

  // Reset per-session flags when switching episodes inside player, before the new film is drawn over the old one's
  $effect.pre(() => {
    void session.session_id;
    resetHud();
    cancelScrub();
    barOnly = false;
    stopped = null;
    autoAudioApplied = false;
    subtitleOffset = 0;
    playError = '';
    status = null;
    asking = null;
    asked = ended = false;
    nextWaits = null;
    waiting = true;
    paused = false;
    currentTime = duration = 0;
    landing = false;
    lastReportedWall = 0;
    // a new session (a retry, the next episode) starts the remote on the bar, as the first one does
    queueMicrotask(() => barEl?.focus());
  });

  // the remote starts on the bar
  $effect(() => barEl?.focus());

  // over a film with no controls up, the button offered has the remote
  $effect(() => {
    if (!activeSkip || hudVisible || asking) return;
    containerEl?.querySelector<HTMLElement>('.skip-pill')?.focus();
  });

  // Samples the bytes served once a second, only while the figures are shown.
  $effect(() => {
    if (!figuresShown) return;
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
    untrack(syncTracks);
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
    let pressed = false;
    function onKeyDown(e: KeyboardEvent) {
      pressed = true;
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      // what covers the film is modal: the arrows and Tab move between its buttons, Enter and space are the focused
      // button's own, and every other key goes nowhere
      const bubble = containerEl?.querySelector<HTMLDialogElement>('dialog[open]');
      const modal = bubble ?? failEl ?? (asking === 'next' ? containerEl?.querySelector('.next') : null);
      if (modal) {
        const move = e.key === 'Tab' ? (e.shiftKey ? 'left' : 'right') : e.key.startsWith('Arrow') ? e.key.slice(5).toLowerCase() : null;
        if (move) {
          e.preventDefault();
          if (!moveSpatialFocus(move as Direction, modal) && move === 'up' && modal.matches('.next')) seeCredits();
        } else if (e.key === 'Escape' || e.key === 'Backspace') {
          e.preventDefault();
          if (bubble) bubble.close();
          else if (failEl) exitPlayer();
          else if (ended) exitPlayer();
          else seeCredits();
        }
        return;
      }
      switch (e.key) {
        case 'Escape':
        case 'Backspace':
          e.preventDefault();
          barOnly = false;
          if (sliding && scrub !== null) {
            slides = null;
            glide(currentTime, 350, dropScrub);
          } else if (scrub !== null) {
            dropScrub();
          } else if (asking && !ended) {
            // the question over the credits goes and the credits go on; at the end it stays
            void setAsking(null);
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
        // left and right on the bar skip; anywhere else every arrow moves the focus
        case 'ArrowLeft':
        case 'ArrowRight':
        case 'ArrowUp':
        case 'ArrowDown': {
          e.preventDefault();
          const shown = hudVisible;
          const active = document.activeElement;
          const card = active?.closest('.ask');
          if (card && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
            bumpHud();
            moveSpatialFocus(e.key === 'ArrowLeft' ? 'left' : 'right', card);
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
          } else if (e.key === 'ArrowUp' && active === barEl && !activeSkip) {
            // the last button is the one asked for most
            containerEl.querySelector<HTMLElement>('.icons button:last-child')?.focus();
          } else {
            moveSpatialFocus(e.key.slice(5).toLowerCase() as Direction, containerEl);
          }
          break;
        }
        case '-':
          e.preventDefault();
          void level.turn('sound', -0.1);
          bumpHud();
          break;
        case '=':
        case '+':
          e.preventDefault();
          void level.turn('sound', 0.1);
          bumpHud();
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
        case 'g':
        case 'G':
          e.preventDefault();
          setSubtitleOffset(subtitleOffset - SUBTITLE_OFFSET_STEP);
          break;
        case 'h':
        case 'H':
          e.preventDefault();
          setSubtitleOffset(subtitleOffset + SUBTITLE_OFFSET_STEP);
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
            seekTo(activeSkip.end_secs);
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
          setPref({ figures: !figures });
          break;
      }
    }

    // the release of a held arrow ends its scan and lands it
    function onKeyUp(e: KeyboardEvent) {
      pressed = false;
      if (holdTimer !== null && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) commitScrub();
    }

    // the remote's finger: a slide is taken from the arrows on its first move, the only one that can be cancelled
    let finger: Touch | undefined;
    let taken = false;
    function onTouchStart(e: TouchEvent) {
      finger = e.touches[0];
      taken = false;
      startSlide(pressed);
    }
    function onTouchMove(e: TouchEvent) {
      const from = finger;
      finger = e.touches[0];
      if (!from || !(taken || e.cancelable) || !document.documentElement.matches('.remote')) return;
      slide(e, finger.clientX - from.clientX, finger.clientY - from.clientY);
      taken ||= e.defaultPrevented;
    }
    function onTouchEnd(e: TouchEvent) {
      if (taken) coast(e.timeStamp - slidAt);
    }

    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('keyup', onKeyUp);
    window.addEventListener('touchstart', onTouchStart, { passive: true });
    // Svelte's own ontouchmove is passive and could not cancel
    window.addEventListener('touchmove', onTouchMove, { passive: false });
    window.addEventListener('touchend', onTouchEnd, { passive: true });
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('keyup', onKeyUp);
      window.removeEventListener('touchstart', onTouchStart);
      window.removeEventListener('touchmove', onTouchMove);
      window.removeEventListener('touchend', onTouchEnd);
      if (hideHudTimer !== null) window.clearTimeout(hideHudTimer);
      if (statusTimer !== null) window.clearTimeout(statusTimer);
      if (sleepTimer !== null) window.clearTimeout(sleepTimer);
      if (tapTimer !== null) window.clearTimeout(tapTimer);
      cancelScrub();
      level.leave();
      sendStopOnce();
      // Release the decoder after reading the position, even if the detached video survives.
      videoEl?.removeAttribute('src');
      videoEl?.load();
    };
  });
  // what the host said of the film, until it opens
  let length = $derived(duration || session.duration_ms / 1000);
  let reached = $derived(duration > 0 ? currentTime : startOf(length));
  let shownTime = $derived(scrub ?? reached);
  // a ten-second skip needs no picture
  let previewing = $derived(scrub !== null && mark?.speed !== 0);
  const PLACE_NAMES = { recap: 'player.afterRecap', intro: 'player.afterIntro', credits: 'player.atCredits' } as const;
  // where a coasting needle rather stops, and what it says there
  let places = $derived([
    { at: currentTime, name: 'player.whereYouWere' },
    ...(marks ?? []).map((m) => ({ at: m.kind === 'credits' ? m.start_secs : m.end_secs, name: PLACE_NAMES[m.kind] })),
  ]);
  let place = $derived(places.find(({ at }) => Math.abs(at - shownTime) < 0.5)?.name);
  let played = $derived(length > 0 ? Math.min(1, shownTime / length) : 0);
  // in minutes, read again as the film moves or the controls come back: the words change once a minute
  let ticked = $state(0);
  let nowMinute = $derived.by(() => {
    void [currentTime, hudVisible, ticked];
    return Math.floor(Date.now() / 60_000);
  });
  // a question left waiting over an ended film keeps its clock right
  $effect(() => {
    if (!ended || asking !== 'next') return;
    const timer = window.setInterval(() => ticked++, 60_000);
    return () => window.clearInterval(timer);
  });
  let endMinute = $derived.by(() => {
    void hudVisible;
    return length > 0 ? Math.floor((Date.now() + ((length - reached) * 1000) / playbackSpeed) / 60_000) : null;
  });
  let stopMinute = $derived(stopAt === null ? Infinity : Math.floor(stopAt / 60_000));

  function clock(minute: number): string {
    return new Date(minute * 60_000).toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' });
  }
</script>

{#snippet tenSeconds(back: boolean, secs = 10)}
  <g transform={back ? 'matrix(-1 0 0 1 24 0)' : undefined}
    ><path d="M12 1.5A10.5 10.5 0 1 0 20.6 6" /><path d="M9.6 -0.6L12.4 1.5L9.6 3.6" /></g
  ><text x="12" y="15.6">{secs}</text>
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
      {@render tenSeconds(m.back)}
    {/if}
  </svg>{#if !m.back && m.speed}<span class="speed">{m.speed}×</span>{/if}
{/snippet}

<!-- for a pointer or a finger alone: the remote acts on the bar, and a press leaves the focus there -->
{#snippet pointerButton(name: string, label: string, icon: IconName | { back: boolean }, act: () => void)}
  <button
    type="button"
    class={`round lit ${name}`}
    tabindex="-1"
    aria-label={translate(lang, label)}
    onmousedown={(e) => e.preventDefault()}
    onclick={act}
    >{#if typeof icon === 'string'}<Icon name={icon} />{:else}<svg class="ten" viewBox="-1 -1 26 26" aria-hidden="true">{@render tenSeconds(icon.back)}</svg>{/if}</button
  >
{/snippet}

{#snippet stats()}
  <dl class="stats glass-raised t-tabular">
    <div><dt>{translate(lang, 'player.resolution')}</dt><dd>{videoWidth} x {videoHeight}</dd></div>
    <div><dt>{translate(lang, 'player.frames')}</dt><dd>{totalFrames} ({translate(lang, 'player.dropped')} {droppedFrames})</dd></div>
    <div><dt>{translate(lang, 'player.buffer')}</dt><dd>{bufferAheadSecs.toFixed(1)}s</dd></div>
    <div><dt>{translate(lang, 'player.throughput')}</dt><dd>{streamMBps === null ? '-' : `${streamMBps.toFixed(1)} MB/s`} · {(streamBytes / 1e6).toFixed(0)} MB</dd></div>
    <div><dt>{translate(lang, 'player.spoken')}</dt><dd>{audioTracks.find((t) => t.enabled)?.label ?? '-'}</dd></div>
    <div><dt>{translate(lang, 'player.subtitles')}</dt><dd>{textTracks.find((t) => t.showing)?.label ?? '-'}</dd></div>
    <div><dt>{translate(lang, 'player.playback')}</dt><dd>{formatSpeed(playbackSpeed)}x · {zoomLabel(zoomMode)}</dd></div>
    <div><dt>{translate(lang, 'player.subtitleOffset')}</dt><dd>{formatSubtitleOffset(subtitleOffset, lang)}</dd></div>
    <div><dt>{translate(lang, 'player.time')}</dt><dd>{formatTimecode(currentTime)} / {formatTimecode(duration)}</dd></div>
    <div><dt>{translate(lang, 'player.source')}</dt><dd>{session.is_stitch_source ? 'Stitch AppSource' : 'HTTP Range'} · {jitless ? 'JITless' : 'JIT'}</dd></div>
  </dl>
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="player-root"
  data-level
  style:--menu-w={menuName === 'speed' || menuName === 'sleep' ? '20.5rem' : '31rem'}
  class:asking={!!asking && asking !== 'next'}
  class:offering={asking === 'next'}
  class:opening={duration === 0}
  bind:this={containerEl}
  onpointermove={drag}
  onpointerdown={press}
  onpointerup={(e) => e.isPrimary && release(true)}
  onpointercancel={(e) => e.isPrimary && release(false)}
  onwheel={wheel}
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
    onwaiting={() => (waiting = true)}
    oncanplay={() => (waiting = false)}
    onended={handleEnded}
    onseeked={() => {
      landing = false;
      if (scrub === null) mark = null;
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
  <canvas bind:this={landingEl} class={`landing zoom-${zoomMode}`} class:shown={landing && asking !== 'next'} aria-hidden="true"></canvas>

  {#if upright.current}
    <img class="glow" use:picture={[api.artworkUrl('backdrop', session.title_id)]} alt="" />
  {/if}

  {#if waiting && !paused && !playError && asking !== 'next'}<Wait {lang} />{/if}

  {#key leap}
    {#if leap}
      <div
        class="leap"
        class:back={leap.back}
        class:further={leap.secs > 10}
        aria-hidden="true"
        onanimationend={(e) => e.target === e.currentTarget && (leap = null)}
      >
        <svg viewBox="-1 -1 26 26">{@render tenSeconds(leap.back, leap.secs)}</svg>
      </div>
    {/if}
  {/key}

  {#if status}<Status {status} />{/if}

  {#if playError}
    <div class="failure glass-raised" bind:this={failEl}>
      <p class="message">{playError}</p>
      {#if playErrorDetail}<p class="why">{playErrorDetail}</p>{/if}
      <div class="failure-actions">
        <button type="button" class="btn btn-primary" onclick={retryPlay}>{translate(lang, 'common.retry')}</button>
        <button type="button" class="btn" onclick={exitPlayer}>{translate(lang, 'common.back')}</button>
      </div>
    </div>
  {/if}

  <!-- under whatever stands at the foot, the controls or the question, so either reads over a bright picture -->
  <div class="scrim" class:deep={previewing} class:hidden={(!hudVisible && !asking) || asking === 'next' || !!playError}></div>
  <div
    class="hud"
    class:hidden={!hudVisible || asking === 'next' || !!playError}
    class:bar-only={barOnly || previewing}
    class:seeking={previewing}
    class:choosing={menuShown}
    class:pointed
  >
    <div class="top">
      {@render pointerButton('exit', 'player.back', upright.current ? 'open' : 'back', exitPlayer)}
      {#if document.fullscreenEnabled || upright.current}{@render pointerButton('expand', 'player.fullscreen', 'expand', toggleFullscreen)}{/if}
      {#if upright.current}<Logo titleId={session.title_id} name={session.title} />{/if}
      <div class="clock t-tabular">
        <span class="hour">{clock(nowMinute)}</span>
        {#if endMinute !== null}<span class="end">{translate(lang, stopMinute < endMinute ? 'player.stopsAt' : 'player.endsAt', { time: clock(Math.min(stopMinute, endMinute)) })}</span>{/if}
      </div>
    </div>

    {#if figuresShown}{@render stats()}{/if}

    <div class="foot">
      {#if activeSkip}
        <button
          type="button"
          class="skip-pill btn btn-primary"
          style:--panel={`${panelHeight}px`}
          onclick={() => activeSkip && seekTo(activeSkip.end_secs)}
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

      <div class="panel" bind:this={panelEl} bind:clientHeight={panelHeight}>
        <div class="heading">
          <!-- a film's name is its logo, which an upright screen has under the picture -->
          {#if session.subtitle !== null}
            <strong>{heading.title}</strong>
          {:else if !upright.current}
            <Logo titleId={session.title_id} name={session.title} />
          {/if}
          {#if heading.place}<span>{heading.place}</span>{/if}
        </div>

        <div class="transport">
          {@render pointerButton('', 'player.skipBack', { back: true }, () => tap(true))}
          {@render pointerButton(playing ? 'toggle' : 'toggle play', playing ? 'player.pause' : 'player.play', playing ? 'pause' : 'play', togglePlay)}
          {@render pointerButton('', 'player.skipForward', { back: false }, () => tap(false))}
        </div>

        {#if !asking && !upright.current}
          <div class="icons">
            {#each actions as a (a.icon)}
              <button
                type="button"
                class="round lit"
                data-opens={a.menu ?? a.icon}
                aria-haspopup={a.menu && 'dialog'}
                aria-expanded={a.menu && menuShown && (menuName === a.menu || (menuName === 'display' && a.menu === 'language'))}
                onclick={(e) => a.act(e.currentTarget)}
              >
                {#if a.menu === 'speed' && playbackSpeed !== 1}<span class="rate">{a.value}</span>{:else}<Icon name={a.icon} />{/if}
                <span class="name">{a.label}</span>
              </button>
            {/each}
          </div>
        {/if}

        <div class="scrubber-wrap" style:--played={played}>
          {#if previewing}<span class="was" style:left={`${(currentTime / duration) * 100}%`}></span>{/if}
          <!-- a drag holds the film, shows where it would land and seeks once, on the release -->
          <!-- svelte-ignore a11y_autofocus -->
          <input
            autofocus
            bind:this={barEl}
            class="scrubber"
            type="range"
            min="0"
            max={length || 1}
            step="0.5"
            value={shownTime}
            aria-label={translate(lang, 'player.seek')}
            oninput={(e) => {
              const to = Number(e.currentTarget.value);
              if (!sliding) holdFilm();
              moveScrub(to - shownTime);
              bumpHud();
            }}
            onchange={() => commitScrub(resumes)}
          />
          {#if previewing}<ScrubPreview
              bind:this={preview}
              src={mediaSrc}
              at={shownTime}
              from={currentTime}
              end={duration}
              on={place && translate(lang, place)}
            />{/if}
        </div>

        <span class="time-now t-tabular" class:leads={mark?.back}
          >{#if mark?.back}{@render stateMark(mark)}{/if}{formatTimecode(shownTime)}{#if mark && !mark.back}{@render
              stateMark(mark)}{:else if paused && !mark}<svg class="mark" data-mark="paused" viewBox="0 0 24 24" aria-hidden="true"
              ><circle cx="12" cy="12" r="10.5" /><path d="M9.5 8v8M14.5 8v8" /></svg
            >{/if}</span
        >
        <span class="time-end t-tabular">-{formatTimecode(Math.max(0, length - shownTime))}</span>
      </div>

      {#if upright.current}
        <div class="rows">
          {#if following.length > 0}
            <section>
              <h2>{translate(lang, 'player.upNext')}</h2>
              {#each following as ep (ep.file_id)}
                <button type="button" class="episode" onclick={() => playEpisode(ep)}>
                  <span class="picture highlight"><img use:picture={[still(ep)]} alt="" /></span>
                  <span>
                    <strong>{ep.season === null || ep.episode === null ? formatEpisodeHeading(ep, lang, spoilers.hide) : heading.season === ep.season ? translate(lang, 'search.inEpisode', { episode: ep.episode }) : translate(lang, 'home.episodeLong', { season: ep.season, episode: ep.episode })}</strong>
                    <span>{formatDuration(ep.runtime_secs, lang)}</span>
                  </span>
                </button>
              {/each}
            </section>
          {/if}
          {#each [...actions].reverse() as a (a.icon)}
            <button type="button" class="line glass-raised" data-opens={a.menu ?? a.icon} onclick={(e) => a.act(e.currentTarget)}>
              <Icon name={a.icon} />
              {a.label}
              <span>{a.value}</span>
              <Icon name="next" />
            </button>
          {/each}
        </div>
      {/if}
    </div>
  </div>

  <Menu bind:this={menu} bind:shown={menuShown} label={translate(lang, MENU_NAMES[menuName])} items={menuItems} />

  {#if asking === 'next' && session.next_episode}
    {@const next = session.next_episode}
    <NextEpisode
      {lang}
      episode={next}
      minute={nowMinute}
      speed={playbackSpeed}
      {usualEnd}
      waits={nextWaits === true}
      elapsed={Math.min(1, nextGone)}
      pointed={pointed || upright.current}
      {clock}
      fades={!calm && duration > 0}
      onYes={() => playEpisode(next)}
      onNo={exitPlayer}
      onCredits={ended ? null : seeCredits}
    />
  {:else if asking && asking !== 'next'}
    <div class="ask glass-raised">
      <div class="ask-words">
        <span>{translate(lang, asking === 'verdict' ? 'player.verdictAsk' : 'player.afterThis')}</span>
        <strong>{asking === 'verdict' ? session.title : asking.name}</strong>
      </div>
      {#if asking === 'verdict'}
        {#each VERDICTS as [verdict, key] (verdict)}
          <button type="button" class="btn ask-glyph" onclick={() => answer(verdict)}>
            <Icon name={verdict} />
            {translate(lang, key)}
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
    animation: appear var(--dur-overlay-out) ease-out;
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    touch-action: none;
    /* clear of the screen's foot, and what an open tab or the question takes there */
    --foot: 4rem;
    --under: 15.625rem;
  }

  .video-el {
    width: 100%;
    height: 100%;
    background: #000;
    /* of the height of a 16:9 picture however the screen is held, and no smaller than what the system writes */
    --cue-scale: 1;
    --cue-size: calc(var(--cue-scale) * max(17px, min(4.2vh, 2.3625vw)));
    font-size: var(--cue-size);
    --cue-bg: transparent;
    --cue-shadow:
      0 2px 0.375rem rgba(0, 0, 0, 0.95),
      0 0 2px rgba(0, 0, 0, 0.98);
  }

  .zoom-fit {
    object-fit: contain;
  }

  .zoom-fill {
    object-fit: cover;
  }

  .zoom-stretch {
    object-fit: fill;
  }

  .landing {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    transform-origin: 0 0;
    visibility: hidden;
    pointer-events: none;
  }

  .landing.shown {
    visibility: visible;
  }



  .video-el.sub-size-small {
    --cue-scale: 0.85;
  }

  .video-el.sub-size-large {
    --cue-scale: 1.25;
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

  /* only durations shrink where motion is reduced: a delay keeps it up long enough to read */
  .leap {
    position: absolute;
    top: 0;
    right: 0;
    width: 33.333%;
    height: 100%;
    display: grid;
    place-items: center;
    pointer-events: none;
    animation: leap-out var(--dur-overlay-out) 700ms ease-in both;
  }

  .leap.back {
    right: auto;
    left: 0;
  }

  .leap svg {
    overflow: visible;
    box-sizing: content-box;
    width: 9rem;
    height: 9rem;
    padding: 5.5rem;
    background: radial-gradient(closest-side, rgb(0 0 0 / 0.6), transparent);
    color: var(--white);
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
    animation: leap-in 300ms var(--ease-calm);
  }

  /* a tap more finds the last one still drawn */
  .leap.further svg {
    animation-name: leap-further;
  }

  @keyframes leap-in {
    from {
      opacity: 0;
      transform: scale(0.8);
    }
  }

  @keyframes leap-further {
    from {
      transform: scale(0.88);
    }
  }

  @keyframes leap-out {
    to {
      opacity: 0;
    }
  }

  .hud,
  .scrim {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }

  .scrim {
    background:
      linear-gradient(to top, rgb(0 0 0 / 0.78), transparent 70%),
      linear-gradient(to bottom, rgb(var(--ink) / 0.7), transparent 22%);
  }

  /* the pictures of a seek stand out of a film held in the dark */
  .scrim::after {
    content: '';
    position: absolute;
    inset: 0;
    background: rgb(0 0 0 / 0.5);
    opacity: 0;
    transition: opacity 300ms var(--ease-calm);
  }

  .scrim.deep::after {
    opacity: 1;
  }

  .scrim,
  .top,
  .panel {
    transition: opacity 400ms var(--ease-calm);
  }

  .hud :is(.panel, .skip-pill),
  .pointed :is(.exit, .expand) {
    pointer-events: auto;
  }

  .scrim.hidden {
    opacity: 0;
  }

  @media (min-width: 601px) {
    .player-root:not(.offering) .hud.hidden .top,
    .hud.hidden .panel,
    /* a long bubble reaches the clock */
    .hud:is(.bar-only, .choosing) .top {
      opacity: 0;
    }

    .hud.hidden :is(.panel, .exit, .expand) {
      pointer-events: none;
    }

    /* over the credits the film goes to its corner, the question under it: a quarter of the screen (NextEpisode's
       .credits stands on the same place) */
    .video-el {
      transform-origin: top right;
      transition: transform 500ms var(--ease-calm);
    }

    /* another film is born whole */
    .opening .video-el {
      transition: none;
    }

    .offering .video-el {
      transform: translate(calc(-1 * var(--gutter)), 8.5rem) scale(0.25);
      border-radius: 5.5rem;
    }
  }

  .offering :is(.skip-pill, .end) {
    display: none;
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

  .heading :global(.logo),
  .top :global(.logo) {
    width: 26rem;
    height: 6rem;
    margin: 0;
    align-items: flex-end;
    justify-content: flex-start;
    text-align: left;
  }

  :is(.heading, .top) :global(.logo img) {
    object-position: left bottom;
  }

  .top :is(.exit, .expand) {
    opacity: 0;
    transition: opacity 400ms var(--ease-calm);
  }

  .pointed :is(.exit, .expand) {
    opacity: 1;
  }

  .clock {
    order: 2;
    margin-left: auto;
    font-size: 1.625rem;
    font-weight: 500;
    text-align: right;
    white-space: nowrap;
    color: var(--white);
    text-shadow: 0 0 1rem rgb(0 0 0 / 0.4);
  }

  .end {
    display: block;
    margin-top: 0.25rem;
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
      'head play icons' auto
      'bar bar bar' auto
      'now . left' auto / minmax(0, 1fr) auto auto;
    align-items: end;
  }

  .heading {
    grid-area: head;
    display: flex;
    flex-direction: column;
    min-width: 0;
    font-size: 2.125rem;
    color: rgb(255 255 255 / 0.74);
  }

  .heading > * {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .heading strong {
    font-size: 3.625rem;
    font-weight: 680;
    line-height: 1.15;
    color: var(--white);
  }

  .icons {
    grid-area: icons;
    justify-self: end;
    display: flex;
    gap: 1.5rem;
    margin-bottom: 2.25rem;
  }

  .icons .round {
    --icon: 3.25rem;
    /* its name under it stays the size it is */
    --focus-wide: 1;
    position: relative;
    width: 6.25rem;
    height: 6.25rem;
    background: rgb(255 255 255 / 0.16);
    color: var(--white);
  }

  .icons .round[aria-expanded='true'] {
    background: var(--lit);
    color: var(--on-white);
  }

  .icons :global(svg) {
    stroke-width: 1.9;
  }

  .rate {
    font-size: 1.75rem;
    font-weight: 680;
    letter-spacing: -0.03em;
  }

  .icons .name {
    position: absolute;
    top: calc(100% + 0.625rem);
    font-size: 1.75rem;
    font-weight: 500;
    line-height: 1;
    white-space: nowrap;
    color: var(--white);
    opacity: 0;
    transition: opacity var(--dur-focus) ease-out;
  }

  /* the last one's ends where the bar does */
  .icons .round:last-child .name {
    right: 0;
  }

  .icons .round:is(:focus-visible, :hover, [aria-expanded='true']) .name {
    opacity: 1;
  }

  .scrubber-wrap {
    grid-area: bar;
    position: relative;
    container-type: inline-size;
    height: 0.75rem;
    margin: 2.375rem 0 1.625rem;
    border-radius: 0.375rem;
    background: linear-gradient(to right, var(--white) calc(var(--played) * 100%), rgb(255 255 255 / 0.3) calc(var(--played) * 100%));
  }

  /* where the film was as the needle left it */
  .was {
    position: absolute;
    top: 50%;
    width: 0.25rem;
    height: 1.75rem;
    border-radius: 0.125rem;
    background: var(--white);
    box-shadow: 0 0 0 0.125rem rgb(0 0 0 / 0.5);
    translate: -50% -50%;
  }

  /* the range over the bar's picture is its needle and its reach */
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
    width: 0.5rem;
    height: 1.25rem;
    border-radius: 0.25rem;
    background: var(--white);
  }

  .scrubber:focus-visible::-webkit-slider-thumb {
    height: 2.375rem;
    box-shadow: 0 0.125rem 0.75rem rgb(0 0 0 / 0.5);
  }

  .time-now,
  .time-end {
    font-size: 1.75rem;
    font-weight: 500;
    white-space: nowrap;
    color: var(--white);
  }

  .time-now {
    grid-area: now;
    justify-self: start;
  }

  .time-end {
    grid-area: left;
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
  :is(.mark, .leap, .ten) text {
    fill: currentColor;
    stroke: none;
  }

  :is(.mark, .leap, .ten) text {
    font-size: 8px;
    font-weight: 700;
    text-anchor: middle;
  }

  .speed {
    margin: 0 0.5rem;
  }

  /* a skip or a scan from a hidden overlay draws the bar alone */
  @media (min-width: 601px) {
    .hud.bar-only :is(.heading, .icons, .transport) {
      visibility: hidden;
    }

    /* and they stay away until it has faded, or come back at once */
    .hud :is(.heading, .icons, .transport) {
      transition: none;
    }

    .hud.hidden :is(.heading, .icons, .transport) {
      transition: visibility 0s 400ms;
    }

    /* the pill has the corner while the controls are away */
    .hud.hidden .skip-pill {
      translate: 0 calc(var(--panel) + var(--s24));
    }
  }

  /* its place is the pictures' */
  .hud.seeking .skip-pill {
    visibility: hidden;
  }

  .round {
    flex: none;
    display: grid;
    place-items: center;
    width: 4.125rem;
    height: 4.125rem;
    border-radius: 50%;
  }

  .exit {
    background: var(--glass-control);
    box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.2), inset 0 0 0 1px rgb(255 255 255 / 0.07);
  }

  .round {
    --icon: 1.875rem;
  }

  .ten {
    overflow: visible;
    width: 3.375rem;
    height: 3.375rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  /* for a pointer or a finger: the remote plays from the bar */
  .transport {
    grid-area: play;
    visibility: hidden;
    display: none;
    align-items: center;
    gap: 1.25rem;
    margin-bottom: 2.25rem;
  }

  @media (any-pointer: fine), (any-pointer: coarse) {
    .panel {
      grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    }

    .transport {
      display: flex;
    }
  }

  .pointed .transport {
    visibility: visible;
  }

  .transport .round {
    --icon: 2.125rem;
    width: 4.875rem;
    height: 4.875rem;
  }

  .transport .toggle {
    --icon: 2.375rem;
    width: 5.75rem;
    height: 5.75rem;
    background: var(--lit);
    color: var(--on-white);
  }

  .ask {
    position: absolute;
    left: var(--gutter);
    right: var(--gutter);
    bottom: var(--foot);
    min-height: var(--under);
    display: flex;
    border-radius: 2.75rem;
    animation: rise 350ms var(--ease-calm);
  }

  .stats {
    position: absolute;
    top: var(--overscan);
    left: var(--gutter);
    display: grid;
    gap: 0.75rem;
    margin: 0;
    padding: 1.5rem 2rem;
    border-radius: 2rem;
    pointer-events: none;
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

  /* under the buttons of the head */
  @media (any-pointer: fine), (any-pointer: coarse) {
    .stats {
      top: calc(var(--overscan) + 6rem);
    }
  }

  .skip-pill {
    flex: none;
    background: var(--glass), rgb(var(--ink) / 0.66);
    box-shadow: var(--glass-drop), var(--glass-edge);
    animation: rise var(--dur-open) var(--ease-calm);
    transition:
      translate 350ms var(--ease-calm), transform var(--dur-focus) ease-out, z-index 0s var(--dur-focus),
      scale var(--dur-focus) ease-out, background-color var(--dur-ground) ease-out;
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

  @media (min-width: 901px) {
    .ask-words,
    .skip-pill {
      font-size: 1.625rem;
    }

    .ask-words strong {
      font-size: 2.125rem;
    }
  }

  .ask-glyph {
    padding: 1rem 1.5rem;
  }

  .ask-glyph {
    --icon: 1.75rem;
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
    animation: appear var(--dur-overlay-out) ease-out;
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

  /* tablets and phones on their side: everything within a finger's reach */
  @media (max-width: 1199px), (any-pointer: coarse) {
    .player-root {
      --foot: var(--overscan);
      --under: 18rem;
    }

    .top :is(.exit, .expand) {
      opacity: 1;
      pointer-events: auto;
    }

    .clock {
      margin-left: auto;
    }

    .transport {
      visibility: visible;
    }

    .heading strong {
      font-size: 2.75rem;
    }

    .icons {
      gap: 1rem;
    }

    .icons .round {
      --icon: 2.75rem;
      width: 5.25rem;
      height: 5.25rem;
    }

    .round {
      width: 4.4rem;
      height: 4.4rem;
    }

    .player-root .btn {
      min-height: 4.4rem;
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

  }

  /* a phone held upright: the film at the top of the screen, all it needs under it, no glass to fade */
  @media (max-width: 600px) {
    .player-root {
      --foot: calc(1.2rem + var(--inset-bottom));
      --top: var(--inset-top);
      display: block;
      overflow: hidden auto;
      touch-action: manipulation;
      padding-top: var(--top);
      background: rgb(var(--ink));
      scrollbar-width: none;
    }

    .player-root.offering {
      overflow: hidden;
    }

    .scrubber {
      touch-action: none;
    }

    .video-el {
      position: sticky;
      z-index: 1;
      top: 0;
      display: block;
      height: auto;
      aspect-ratio: 16 / 9;
      /* nothing scrolls by above it */
      box-shadow: 0 calc(-1 * var(--top)) rgb(var(--ink));
    }

    /* over the film, its line above the ring and between the two buttons: the foot is a skip's */
    .player-root > :global(:is(.wait, .goes-on)) {
      position: fixed;
      z-index: 2;
      top: calc(var(--top) + 28.125vw - 2.5rem);
    }

    .leap {
      position: fixed;
      z-index: 2;
      top: var(--top);
      height: 56.25vw;
    }

    .leap svg {
      width: 5.5rem;
      height: 5.5rem;
      padding: 3rem;
    }

    .player-root > :global(.goes-on) {
      translate: 0 calc(-100% - 0.7rem);
      padding: 0 6.4rem;
      text-wrap: balance;
    }

    /* the title's own picture, drawn small and blown up: a soft light behind the words for little work */
    .glow {
      position: fixed;
      z-index: -1;
      top: 50%;
      left: 50%;
      width: 25vw;
      height: 25vh;
      max-width: none;
      object-fit: cover;
      filter: blur(1.2rem) brightness(0.35) saturate(1.4);
      transform: translate(-50%, -50%) scale(5.6);
    }

    .scrim,
    .hour,
    .offering .hud,
    .failure ~ .hud {
      display: none;
    }

    .hud {
      position: static;
      pointer-events: auto;
      display: grid;
      grid-template-columns: minmax(0, 1fr) auto;
      align-items: center;
      padding: 2.4rem 2rem calc(3rem + var(--inset-bottom));
    }

    .asking .hud {
      padding-bottom: 1.2rem;
    }

    .top,
    .foot {
      display: contents;
    }

    .top .exit,
    .expand {
      position: fixed;
      z-index: 2;
      top: calc(var(--top) + 1.2rem);
      left: 1.2rem;
      background: var(--glass), rgb(var(--ink) / 0.55);
      backdrop-filter: var(--glass-blur);
      -webkit-backdrop-filter: var(--glass-blur);
      box-shadow: var(--glass-drop), var(--glass-edge);
      transition: opacity 400ms var(--ease-calm);
    }

    .expand {
      left: auto;
      right: 1.2rem;
    }

    .hud.hidden :is(.exit, .expand) {
      opacity: 0;
      pointer-events: none;
    }

    .round {
      --icon: 2.2rem;
    }

    .top :global(.logo) {
      width: 18.6rem;
      height: 3.2rem;
      margin: 0;
    }

    .top :global(.title) {
      font-size: 2.4rem;
    }

    .clock {
      order: 0;
    }

    .end {
      margin: 0;
      font-size: 1.5rem;
    }

    .panel {
      grid-column: 1 / -1;
      grid-template:
        'head head' auto
        'bar bar' auto
        'now left' auto
        'play play' auto / minmax(0, 1fr) auto;
      padding: 1rem 0 0;
    }

    .heading {
      gap: 0.3rem;
      font-size: 1.5rem;
    }

    .heading strong {
      font-size: 1.7rem;
      font-weight: 600;
      letter-spacing: -0.012em;
    }

    .scrubber-wrap {
      height: 0.6rem;
      margin: 2.4rem 0 1.4rem;
    }

    .scrubber::-webkit-slider-thumb {
      width: 2rem;
      height: 2rem;
    }

    .time-now,
    .time-end {
      font-size: 1.4rem;
      color: var(--text-secondary);
    }

    .transport {
      grid-area: play;
      justify-self: center;
      gap: 4.4rem;
      margin: 0.4rem 0 0;
    }

    .transport .round {
      width: 4.4rem;
      height: 4.4rem;
    }

    .ten {
      width: 100%;
      height: 100%;
    }

    .transport .toggle {
      --icon: 3.4rem;
      width: 7.6rem;
      height: 7.6rem;
    }

    /* over the foot of the film */
    .skip-pill {
      position: fixed;
      z-index: 2;
      top: calc(var(--top) + 56.25vw - 5.6rem);
      right: 1.2rem;
    }

    .rows {
      grid-column: 1 / -1;
      display: grid;
      gap: 1.2rem;
      margin-top: 2.2rem;
    }

    .line {
      --icon: 1.8rem;
      display: flex;
      align-items: center;
      gap: 1.2rem;
      height: 5.6rem;
      padding: 0 1.4rem;
      border-radius: 1.8rem;
      font-size: 1.6rem;
      font-weight: 600;
      white-space: nowrap;
    }

    .line span {
      flex: 1;
      overflow: hidden;
      text-overflow: ellipsis;
      text-align: right;
      font-size: 1.5rem;
      font-weight: 500;
      color: var(--text-secondary);
    }

    section {
      margin: 1rem 0;
    }

    section h2 {
      margin: 0 0 0.5rem;
      font-size: 1.7rem;
      font-weight: 650;
    }

    .episode {
      display: flex;
      align-items: center;
      gap: 1.4rem;
      width: 100%;
      padding: 0.7rem 0;
      text-align: left;
    }

    .episode .picture {
      position: relative;
      flex: none;
      overflow: hidden;
      width: 11.8rem;
      height: 6.6rem;
      border-radius: 1rem;
      background: var(--glass-well);
    }

    .episode img {
      width: 100%;
      height: 100%;
      object-fit: cover;
    }

    .episode strong {
      display: block;
      font-size: 1.6rem;
      font-weight: 600;
      line-height: 1.25;
    }

    .episode strong + span {
      display: block;
      margin-top: 0.3rem;
      font-size: 1.4rem;
      color: var(--text-secondary);
    }

    /* between the controls and the rows */
    .stats {
      position: static;
      grid-column: 1 / -1;
      margin-top: 2.2rem;
    }

    .stats,
    .rows {
      order: 1;
    }

    /* at the foot of the screen, and under the last row once it is reached */
    .ask {
      position: sticky;
      z-index: 4;
      inset: auto auto var(--foot);
      margin: 0 1.2rem var(--foot);
      min-height: 0;
      flex-wrap: wrap;
      justify-content: flex-end;
      padding: 1.5rem 1.75rem;
    }

    .ask-words {
      flex: 0 0 100%;
    }

    .failure {
      position: fixed;
    }
  }

  /* no height for both: an open tab stands in the panel's place */
  @media (min-width: 601px) and (max-height: 500px) {
    /* above the pill that skips an intro */
    .leap {
      height: 60%;
    }

    /* above the controls */
    .stats {
      grid-template-columns: repeat(2, auto);
      gap: 0.4rem 3rem;
      padding: 1rem 2rem;
    }
  }
</style>
