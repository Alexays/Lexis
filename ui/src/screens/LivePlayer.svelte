<script lang="ts">
  import { untrack } from 'svelte';
  import { fade } from 'svelte/transition';
  import { api } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import { levels, slideOf } from '../lib/levels.ts';
  import { clock, say } from '../lib/liveWords.ts';
  import type { Channel, Lang } from '../lib/types.ts';
  import ChannelLogo from '../components/ChannelLogo.svelte';
  import Icon from '../components/Icon.svelte';
  import LiveFall from '../components/LiveFall.svelte';
  import { airing, gone } from '../components/LivePicture.svelte';
  import LiveZapper from '../components/LiveZapper.svelte';
  import Ring from '../components/Ring.svelte';
  import Status, { sayLevel, type Said } from '../components/Status.svelte';
  import Wait from '../components/Wait.svelte';

  interface Props {
    lang: Lang;
    channel: Channel;
    /** It has the screen, its sound and the remote; else it goes on behind another one, muted. */
    full: boolean;
    /** The channel it was left on, null when that one is not to go on. */
    onClose: (left: Channel | null) => void;
  }

  let { lang, channel, full, onClose }: Props = $props();

  let root: HTMLDivElement;
  let keep = $state<HTMLButtonElement>();

  let channels = $state.raw<Channel[]>([]);
  // the last read of the list, which the first press may come before
  let listed = Promise.resolve();
  // when it is to be read again; null never
  let until: number | null = 0;
  let current = $state.raw(untrack(() => channel));

  async function read() {
    const held = await api.live().catch(() => null);
    if (!held) return;
    channels = held.channels;
    until = held.guide === 'loading' ? 0 : held.until;
    current = channels.find((c) => c.id === current.id) ?? current;
  }

  /** A channel being opened: on once its first picture is `seen`, over the one on before it until then. */
  interface Stream {
    channel: Channel;
    video?: HTMLVideoElement;
    /** Opened over another, which has the sound until then. */
    over: boolean;
    /** When its first picture came, 0 before. */
    seen: number;
    /** Opened again by itself after the one before it ended. */
    again: boolean;
    ended: boolean;
    /** Opened behind another screen: the host does not count it as watched yet. */
    preview: boolean;
  }
  let streams = $state.raw<Stream[]>([]);
  let opened = $derived(streams.at(-1)?.channel.id);
  let coming = $derived(streams.length > 0 && !streams.at(-1)!.seen);
  // the one on has no picture to go on with
  let stalled = $state(false);
  let paused = $state(false);
  let dead = $state(false);

  // how long a channel is waited for
  const LATE = 12_000;
  // presses closer than this open the last one's channel alone
  const SETTLES = 300;
  let settling = 0;

  // the two channels watched last
  let watched: string | undefined;
  let before: string | undefined;

  /** The one way a channel opens: over the one on, which goes on until the first picture. */
  function tune(again = false) {
    clearTimeout(settling);
    dead = false;
    const on = streams.filter((s) => s.seen);
    streams = [...on, { channel: current, over: on.length > 0, seen: 0, again, ended: false, preview: !full }];
  }

  // a session lasts as long as its video, whenever the host answers
  const play = (stream: Stream) => (v: HTMLVideoElement) => {
    stream.video = v;
    v.muted = stream.over || stream.preview;
    const late = setTimeout(() => lost(stream), LATE);
    v.requestVideoFrameCallback(() => {
      clearTimeout(late);
      arrived(stream);
    });
    const session = api.livePlay(stream.channel.id, stream.preview);
    session.then(
      (s) => v.isConnected && (v.src = api.mediaUrl(s)),
      () => v.isConnected && lost(stream),
    );
    return () => {
      clearTimeout(late);
      v.removeAttribute('src');
      v.load();
      session.then((s) => api.stop({ sessionId: s.session_id })).catch(() => {});
    };
  };

  function arrived(stream: Stream) {
    stream.seen = performance.now();
    streams = [stream];
    stalled = paused = false;
    if (full) heard(stream);
  }

  function heard({ channel: { id } }: Stream) {
    level.give();
    if (watched !== id) [before, watched] = [watched, id];
  }

  // another one asked for by the screen over it
  $effect(() => {
    const to = channel;
    untrack(() => {
      if (to.id === current.id) return;
      current = to;
      tune();
    });
  });

  // Lifted over the screen it goes on behind, or put back there: the same video, which never starts again.
  $effect(() => {
    const lifted = full;
    untrack(() => {
      if (!lifted) {
        shown = null;
        for (const { video } of streams) if (video) video.muted = true;
        return;
      }
      shown = 'banner';
      const on = streams.at(-1);
      // asked for as it was being given up
      if (on?.ended) return tune();
      if (on?.preview) {
        on.preview = false;
        void api.liveWatched(on.channel.id).catch(() => {});
      }
      if (on?.seen) heard(on);
    });
  });

  function lost(stream: Stream) {
    stream.ended = true;
    // one being left, or a picture held: the next press opens a channel anyway
    if (stream !== streams.at(-1) || stream.channel.id !== current.id || (stream.seen && paused)) return;
    // the host ends a stream when its coding changes; one opened again for nothing is dead
    if (stream.seen && !(stream.again && performance.now() - stream.seen < LATE)) return tune(true);
    if (!full) return onClose(null);
    streams = [];
    dead = true;
    stalled = paused = false;
    shown = 'banner';
  }

  // the banner alone, or with what the program tells and the buttons; or the channels around the one on
  let shown = $state<'banner' | 'details' | 'zapper' | null>(null);

  function go(id: string | undefined, wait = SETTLES) {
    const to = channels.find((c) => c.id === id);
    if (!to) return;
    current = to;
    dead = false;
    shown = 'zapper';
    clearTimeout(settling);
    settling = window.setTimeout(settle, wait);
  }

  // one opened over is opened again to go back to: the host ends its session for the next one's
  function settle() {
    const last = streams.at(-1);
    if (last?.channel.id !== current.id || last.ended || (last.seen && paused)) tune();
  }

  async function zap(by: 1 | -1) {
    await listed;
    const at = channels.findIndex((c) => c.id === current.id);
    go(channels.at((at + by) % channels.length)?.id);
  }

  const swap = () => go(watched === current.id ? before : watched);

  function toggle() {
    if (coming) return;
    const v = streams[0]?.video;
    if (!v || v.paused) return tune();
    v.pause();
    paused = true;
    shown ??= 'banner';
  }

  function back() {
    const was = shown;
    // a dead channel has no picture to go back to
    shown = dead ? 'banner' : null;
    if (shown === was) leave();
  }

  // only a remote's screen has a channel go on behind it
  const points = matchMedia('(any-pointer: fine), (any-pointer: coarse)').matches;
  const leave = () => onClose(dead || paused || points ? null : current);

  // a preview sinks into what is behind it; one with the screen, or on a page put aside, gives its session up at once
  const sinks = (node: Element) =>
    fade(node, { duration: node.matches('.full') || document.hidden || matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 250 });

  const favour = () => void api.liveFavourite(current.id, !current.favourite).then(read, () => {});

  function tell(said: Said) {
    status = said;
    clearTimeout(quiet);
    quiet = window.setTimeout(() => (status = null), 1800);
  }

  // Select on the zapper acts as it is let go: held, it keeps the channel
  const HELD = 500;
  let holding = $state(0);

  function hold() {
    holding = window.setTimeout(() => {
      holding = 0;
      tell({ text: say(lang, current.favourite ? 'live.dropped' : 'live.kept', { name: current.name }) });
      favour();
    }, HELD);
  }

  function letUp(e: KeyboardEvent) {
    if (e.key !== 'Enter' || !holding) return;
    clearTimeout(holding);
    holding = 0;
    clearTimeout(settling);
    settle();
    shown = null;
  }

  let hidden = $state(document.hidden);

  // the engine pauses a page put aside
  function onVisible() {
    hidden = document.hidden;
    if (!hidden && !paused && full) tune();
  }

  $effect(() => {
    void current;
    if (!shown || dead || paused || coming) return;
    // the time to read what the program tells
    const timer = setTimeout(() => (shown = null), shown === 'details' ? 15_000 : 4_000);
    return () => clearTimeout(timer);
  });

  // the clock goes while there is something to read it on
  let now = $state(Date.now() / 1000);
  $effect(() => {
    if (!shown || hidden) return;
    const tick = () => {
      const at = Date.now() / 1000;
      // reading `now` here would have the effect run itself again
      if (until !== null && at >= until) listed = read();
      now = at;
    };
    tick();
    const timer = setInterval(tick, 30_000);
    return () => clearInterval(timer);
  });

  let { on, then } = $derived(airing(current, now));

  // null while they are asked for
  let programmes = $state.raw<Awaited<ReturnType<typeof api.liveProgrammes>>['programmes'] | null>(null);
  // the channel the banner is on, once it is the one opened
  let told = $derived(shown === 'details' && opened === current.id ? opened : null);
  $effect(() => {
    if (!told) return;
    let live = true;
    api
      .liveProgrammes(told)
      .then((r) => r.programmes, () => [])
      .then((all) => live && (programmes = all));
    return () => {
      live = false;
      programmes = null;
    };
  });
  let summary = $derived(programmes?.find((p) => p.start === on?.start)?.summary);

  $effect(() => {
    if (full) (shown === 'details' ? keep : root)?.focus({ preventScroll: true });
  });

  let status = $state.raw<Said | null>(null);
  let quiet = 0;
  const level = levels(
    () => streams[0]?.video,
    (way, at) => tell(sayLevel(lang, way, at)),
  );

  tune();
  $effect(() => () => {
    clearTimeout(settling);
    clearTimeout(quiet);
    clearTimeout(holding);
    level.leave();
  });

  function onKeyDown(e: KeyboardEvent) {
    // the press that lifted it is none of its own
    if (!full || e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey) return;
    switch (e.key) {
      // the list reads downwards, and CH+ is the next number
      case 'PageUp':
      case 'ArrowDown':
        void zap(1);
        break;
      case 'PageDown':
      case 'ArrowUp':
        void zap(-1);
        break;
      case 'ArrowLeft':
        if (e.repeat) break;
        if (shown === 'zapper') back();
        else shown = 'zapper';
        break;
      case 'ArrowRight':
        if (!e.repeat) swap();
        break;
      case ' ':
        if (e.repeat) break;
        if (shown === 'zapper') swap();
        else toggle();
        break;
      case 'Enter':
        if (e.repeat) break;
        // the star has its own press
        if (e.target === keep) return;
        if (dead) tune();
        else if (shown === 'zapper') hold();
        else shown = 'details';
        break;
      case 'Escape':
      case 'Backspace':
        if (!e.repeat) back();
        break;
      default:
        return;
    }
    e.preventDefault();
  }

  // The remote's finger becomes no arrow over the picture: its first move is the only one that can be cancelled.
  // Svelte's own ontouchmove is passive and could not.
  $effect(() => {
    const hold = (e: TouchEvent) => {
      if (full && shown !== 'zapper' && e.cancelable && document.documentElement.matches('.remote')) e.preventDefault();
    };
    window.addEventListener('touchmove', hold, { passive: false });
    return () => window.removeEventListener('touchmove', hold);
  });

  // a finger can touch the screen, or a mouse was used, so the buttons are drawn; a remote has its own keys
  let pointed = $state(window.matchMedia('(any-pointer: coarse)').matches);
  let grip: { x: number; y: number; way: ReturnType<typeof slideOf> } | null = null;

  function press(e: PointerEvent) {
    pointed = true;
    if (!e.isPrimary) return;
    // the rows of the zapper lie over the picture a finger slides on
    const onPicture = !(e.target as Element).closest('.hud button');
    grip = onPicture && e.pointerType !== 'mouse' ? { x: e.clientX, y: e.clientY, way: null } : null;
  }

  function drag(e: PointerEvent) {
    if (!grip || !e.isPrimary) return;
    const dy = e.clientY - grip.y;
    grip.way ??= slideOf(grip.x, e.clientX - grip.x, dy);
    if (!grip.way || grip.way === 'across') return;
    level.slide(grip.way, dy);
    grip.y = e.clientY;
  }

  function release(e: PointerEvent) {
    if (!grip || !e.isPrimary) return;
    const by = e.clientX - grip.x;
    if (grip.way === 'across' && e.type === 'pointerup' && Math.abs(by) > 60) void zap(by < 0 ? 1 : -1);
    grip = null;
  }

  function tap(e: MouseEvent) {
    if ((e.target as Element).closest('button')) return;
    if (shown === 'zapper') back();
    else if (dead) tune();
    else shown = shown === 'details' ? null : 'details';
  }
</script>

<svelte:window onkeydown={onKeyDown} onkeyup={letUp} />
<svelte:document onvisibilitychange={onVisible} />

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div
  class="player-root"
  class:full
  class:opens={untrack(() => full)}
  class:seen={streams[0]?.seen}
  class:raised={shown === 'details' && !dead && summary}
  class:detailed={shown === 'details' || (dead && pointed)}
  class:pointed
  tabindex="-1"
  bind:this={root}
  onpointerdown={press}
  onpointermove={drag}
  onpointerup={release}
  onpointercancel={release}
  onclick={tap}
  out:sinks
>
  {#each streams as stream (stream)}
    <!-- svelte-ignore a11y_media_has_caption -->
    <video
      {@attach play(stream)}
      autoplay
      playsinline
      onwaiting={() => (stalled = stream === streams[0])}
      oncanplay={() => (stalled = false)}
      onended={() => lost(stream)}
      onerror={() => lost(stream)}
    ></video>
  {/each}

  <div class="sunk"><LiveFall /></div>

  {#if full}
    {#if coming}<Ring {lang} after={1500} />{:else if stalled && !paused}<Wait {lang} />{/if}

    {#if status}<Status {status} />{/if}

    <div class="hud" class:hidden={!shown || shown === 'zapper'}>
      <div class="shade"></div>
      <div class="top">
        <button type="button" class="exit round lit" tabindex="-1" aria-label={translate(lang, 'player.back')} onclick={leave}><Icon name="back" /></button>
        <span class="clock t-tabular">{clock(lang, now)}</span>
      </div>

      <div class="panel">
        <ChannelLogo channel={current} />
        <div class="heading">
          <strong><span class="number t-tabular">{current.number}</span>{current.name}</strong>
          <span>{dead ? say(lang, 'live.dead') : (on?.title ?? say(lang, 'live.untold'))}</span>
        </div>
        <div class="bar" class:none={!on || dead} style:--gone={`${on ? gone(on, now) : 0}%`}></div>
        <div class="hours">
          {#if dead}
            <span>{say(lang, pointed ? 'live.deadTouched' : 'live.deadPressed')}</span>
          {:else}
            <span class="t-tabular">
              {#if paused && !coming && opened === current.id}
                <svg class="mark" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="10.5" /><path d="M9.5 8v8M14.5 8v8" /></svg>
              {/if}
              {#if on}{translate(lang, 'player.endsAt', { time: clock(lang, on.stop) })}{/if}
            </span>
            {#if then}<span class="then">{say(lang, 'live.next', { title: then.title })}</span>{/if}
          {/if}
        </div>
        {#if summary}<p class="summary">{summary}</p>{/if}
      </div>

      <div class="icons">
        <button type="button" class="channels round lit" tabindex="-1" aria-label={say(lang, 'live.channels')} onclick={() => (shown = 'zapper')}><Icon name="list" /></button>
        <button type="button" class="round lit" class:kept={current.favourite} tabindex="-1" bind:this={keep} onclick={favour}>
          <Icon name="star" />
          <span class="name">{say(lang, current.favourite ? 'live.drop' : 'live.keep')}</span>
        </button>
      </div>
    </div>

    {#if shown === 'zapper'}<LiveZapper {lang} {channels} {current} {now} pressed={!!holding} onPick={(c) => go(c.id, 0)} />{/if}
  {/if}
</div>

<style>
  .player-root {
    position: fixed;
    inset: 0;
    z-index: -1;
    overflow: hidden;
    outline: none;
    pointer-events: none;
    opacity: 0;
    transition: opacity var(--dur-backdrop) ease-out, background-color var(--dur-overlay-out) ease-out;
    --disc: 6.25rem;
    --head: var(--overscan);
    --foot: 4rem;
    /* what the summary takes at the foot: four lines and the space over them */
    --under: 11.5rem;
    /* and the buttons beside the name */
    --beside: 8rem;
  }

  .seen {
    opacity: 1;
  }

  .full {
    z-index: 100;
    background: #000;
    pointer-events: auto;
    touch-action: none;
    opacity: 1;
  }

  .opens {
    animation: appear var(--dur-overlay-out) ease-out;
  }

  video {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    transform-origin: top right;
    transition: transform var(--dur-backdrop) var(--ease-calm);
  }

  /* where the picture of its programme stood */
  .player-root:not(.full) video {
    transform: scale(0.82);
  }

  .sunk {
    transition: opacity var(--dur-overlay-out) ease-out, visibility var(--dur-overlay-out);
  }

  .full .sunk {
    opacity: 0;
    visibility: hidden;
  }

  .hud {
    position: absolute;
    inset: 0;
    background: linear-gradient(to bottom, rgb(var(--ink) / 0.7), transparent 22%);
    pointer-events: none;
    transition: opacity 400ms var(--ease-calm);
  }

  .hud.hidden {
    opacity: 0;
  }

  /* it rises with the words, as dark behind them wherever they stand */
  .shade {
    position: absolute;
    inset: 30% 0 calc(-1 * var(--under));
    background: linear-gradient(to top, rgb(0 0 0 / 0.8) var(--under), transparent);
  }

  .shade,
  .panel,
  .icons {
    transition: translate 350ms var(--ease-calm), opacity 400ms var(--ease-calm);
  }

  .raised :is(.shade, .panel, .icons) {
    translate: 0 calc(-1 * var(--under));
  }

  .top {
    position: absolute;
    top: var(--head);
    left: var(--gutter);
    right: var(--gutter);
    display: flex;
    align-items: center;
  }

  .clock {
    margin-left: auto;
    font-size: 1.625rem;
    font-weight: 500;
    color: var(--white);
    text-shadow: 0 0 1rem rgb(0 0 0 / 0.4);
  }

  .round {
    --icon: 1.875rem;
    display: grid;
    place-items: center;
    width: 4.4rem;
    height: 4.4rem;
    border-radius: 50%;
    background: rgb(255 255 255 / 0.16);
    color: var(--white);
  }

  /* a remote has keys for the way out and for the channels */
  :is(.exit, .channels) {
    display: none;
  }

  .pointed :is(.exit, .channels) {
    display: grid;
  }

  :is(.top .exit, .icons) {
    opacity: 0;
  }

  .top .exit {
    transition: opacity 400ms var(--ease-calm);
  }

  .detailed :is(.exit, .icons) {
    opacity: 1;
  }

  .detailed .hud:not(.hidden) .round {
    pointer-events: auto;
  }

  .panel {
    position: absolute;
    inset: auto var(--gutter) var(--foot);
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    align-items: center;
    column-gap: 2rem;
  }

  .heading {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    min-width: 0;
    padding-right: var(--beside);
    font-size: 2.125rem;
    color: rgb(255 255 255 / 0.82);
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

  .number {
    margin-right: 1.25rem;
    font-weight: 500;
    color: rgb(255 255 255 / 0.74);
  }

  .bar {
    grid-column: 1 / -1;
    height: 0.5rem;
    margin: 2rem 0 1.25rem;
    border-radius: 0.25rem;
    background: linear-gradient(to right, var(--white) var(--gone), rgb(255 255 255 / 0.3) var(--gone));
  }

  .bar.none {
    visibility: hidden;
  }

  .hours {
    grid-column: 1 / -1;
    display: flex;
    justify-content: space-between;
    gap: var(--s40);
    height: 2.25rem;
    font-size: 1.75rem;
    font-weight: 500;
    line-height: 2.25rem;
    white-space: nowrap;
    color: var(--white);
  }

  .hours > :first-child {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  .hours .then {
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-secondary);
  }

  .mark {
    width: 2rem;
    height: 2rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
  }

  .summary {
    position: absolute;
    top: 100%;
    max-width: 88rem;
    margin: 1.5rem 0 0;
    font-size: 1.75rem;
    font-weight: 500;
    line-height: 1.4;
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    overflow: hidden;
    animation: appear var(--dur-overlay-out) ease-out;
  }

  .icons {
    position: absolute;
    right: var(--gutter);
    bottom: calc(var(--foot) + 6.5rem);
    display: flex;
    gap: 1rem;
  }

  .icons .round {
    --icon: 3.25rem;
    /* its name over it stays the size it is */
    --focus-wide: 1;
    position: relative;
    width: 6.25rem;
    height: 6.25rem;
  }

  .icons .round:not(.kept, .channels) :global(svg) {
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
  }

  .name {
    position: absolute;
    /* wider than the room the heading leaves the buttons */
    bottom: calc(100% + 0.625rem);
    right: 0;
    font-size: 1.75rem;
    font-weight: 500;
    line-height: 1;
    white-space: nowrap;
    color: var(--white);
    text-shadow: 0 0 1rem rgb(0 0 0 / 0.4);
    opacity: 0;
    transition: opacity var(--dur-focus) ease-out;
  }

  :focus-visible > .name {
    opacity: 1;
  }

  /* tablets and phones: everything within a finger's reach */
  @media (max-width: 1199px), (any-pointer: coarse) {
    .player-root {
      --head: max(2.5rem, env(safe-area-inset-top));
      --foot: max(2.5rem, env(safe-area-inset-bottom));
    }

    .pointed {
      --beside: 13rem;
    }

    .heading strong {
      font-size: 2.75rem;
    }

    .icons .round {
      --icon: 2.75rem;
      width: 5.25rem;
      height: 5.25rem;
    }
  }

  /* a phone held upright: the words under the picture, the buttons over it */
  @media (max-width: 600px) {
    .player-root {
      --disc: 4.8rem;
      --foot: calc(2.4rem + env(safe-area-inset-bottom));
      --under: 14.5rem;
      --beside: 0rem;
    }

    .panel {
      column-gap: 1.4rem;
    }

    .heading {
      font-size: 1.6rem;
    }

    .heading strong {
      font-size: 2.2rem;
    }

    .number {
      margin-right: 0.8rem;
    }

    .bar {
      margin: 1.6rem 0 1rem;
    }

    .hours {
      gap: 2rem;
      height: 2rem;
      font-size: 1.4rem;
      line-height: 2rem;
    }

    .summary {
      -webkit-line-clamp: 6;
      line-clamp: 6;
      margin-top: 1rem;
      font-size: 1.5rem;
    }

    .clock {
      display: none;
    }

    .icons {
      top: var(--head);
      bottom: auto;
    }

    .raised .icons {
      translate: none;
    }

    .icons .round {
      --icon: 2.2rem;
      width: 4.4rem;
      height: 4.4rem;
    }

    .name {
      display: none;
    }
  }
</style>
