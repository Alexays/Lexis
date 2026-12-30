<script lang="ts">
  import { untrack } from 'svelte';
  import { api } from '../lib/api.ts';
  import { moveSpatialFocus, type Direction } from '../lib/focus.ts';
  import { translate } from '../lib/i18n.ts';
  import { levels, slideOf } from '../lib/levels.ts';
  import { clock, say } from '../lib/liveWords.ts';
  import type { Channel, Lang } from '../lib/types.ts';
  import Channels, { airing, gone, logo, star } from '../components/Channels.svelte';
  import Icon from '../components/Icon.svelte';
  import Ring from '../components/Ring.svelte';
  import Status, { sayLevel, type Said } from '../components/Status.svelte';
  import Wait from '../components/Wait.svelte';

  interface Props {
    lang: Lang;
    channel: Channel;
    onClose: () => void;
  }

  let { lang, channel, onClose }: Props = $props();

  let root: HTMLDivElement;
  let list = $state<HTMLElement>();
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
    streams = [...on, { channel: current, over: on.length > 0, seen: 0, again, ended: false }];
  }

  // a session lasts as long as its video, whenever the host answers
  const play = (stream: Stream) => (v: HTMLVideoElement) => {
    stream.video = v;
    v.muted = stream.over;
    const late = setTimeout(() => lost(stream), LATE);
    v.requestVideoFrameCallback(() => {
      clearTimeout(late);
      arrived(stream);
    });
    const session = api.livePlay(stream.channel.id);
    session.then(
      (s) => v.isConnected && (v.src = api.mediaUrl(s)),
      () => lost(stream),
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
    level.give();
    if (watched !== stream.channel.id) [before, watched] = [watched, stream.channel.id];
  }

  function lost(stream: Stream) {
    stream.ended = true;
    // one being left, or a picture held: the next press opens a channel anyway
    if (stream !== streams.at(-1) || stream.channel.id !== current.id || (stream.seen && paused)) return;
    // the host ends a stream when its coding changes; one opened again for nothing is dead
    if (stream.seen && !(stream.again && performance.now() - stream.seen < LATE)) return tune(true);
    streams = [];
    dead = true;
    stalled = paused = false;
    if (shown !== 'list') shown = 'banner';
  }

  // the banner alone, or with what the program tells and the buttons
  let shown = $state<'banner' | 'details' | 'list' | null>('banner');

  function go(id: string | undefined, wait = SETTLES) {
    const to = channels.find((c) => c.id === id);
    if (!to) return;
    current = to;
    dead = false;
    if (shown !== 'details') shown = 'banner';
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
    if (shown === was) onClose();
  }

  async function favour() {
    await api.liveFavourite(current.id, !current.favourite).then(read, () => {});
  }

  let hidden = $state(document.hidden);

  // the engine pauses a page put aside
  function onVisible() {
    hidden = document.hidden;
    if (!hidden && !paused) tune();
  }

  $effect(() => {
    void current;
    if (!shown || shown === 'list' || dead || paused || coming) return;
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
  // clear of the summary, and left where it is until the next channel's is known
  let raised = $state(false);
  $effect(() => {
    if (shown !== 'details' || dead) raised = false;
    else if (programmes) raised = !!summary;
  });

  $effect(() => {
    if (shown === 'details') keep?.focus({ preventScroll: true });
    else if (shown !== 'list') root.focus({ preventScroll: true });
  });

  let status = $state.raw<Said | null>(null);
  let quiet = 0;
  const level = levels(
    () => streams[0]?.video,
    (way, at) => {
      status = sayLevel(lang, way, at);
      clearTimeout(quiet);
      quiet = window.setTimeout(() => (status = null), 1800);
    },
  );

  tune();
  $effect(() => () => {
    clearTimeout(settling);
    clearTimeout(quiet);
    level.leave();
  });

  function onKeyDown(e: KeyboardEvent) {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (shown === 'list' && !['Escape', 'Backspace', 'ArrowLeft'].includes(e.key)) {
      // a row has its own press, and the list its pages
      if (!e.key.startsWith('Arrow')) return;
      e.preventDefault();
      moveSpatialFocus(e.key.slice(5).toLowerCase() as Direction, list);
      return;
    }
    switch (e.key) {
      case 'PageUp':
      case 'ArrowUp':
        void zap(1);
        break;
      case 'PageDown':
      case 'ArrowDown':
        void zap(-1);
        break;
      case 'ArrowLeft':
        if (e.repeat) break;
        if (shown === 'list') back();
        else shown = 'list';
        break;
      case 'ArrowRight':
        if (!e.repeat) swap();
        break;
      case ' ':
        if (!e.repeat) toggle();
        break;
      case 'Enter':
        if (e.repeat) break;
        // the star has its own press
        if (e.target === keep) return;
        if (dead) tune();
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
      if (shown !== 'list' && e.cancelable && document.documentElement.matches('.remote')) e.preventDefault();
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
    const onPicture = !(e.target as Element).closest('button, .list');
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
    if (shown === 'list') back();
    else if (dead) tune();
    else shown = shown === 'details' ? null : 'details';
  }
</script>

<svelte:window onkeydown={onKeyDown} />
<svelte:document onvisibilitychange={onVisible} />

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div
  class="player-root"
  class:raised
  class:detailed={shown === 'details' || (dead && pointed)}
  class:pointed
  tabindex="-1"
  bind:this={root}
  onpointerdown={press}
  onpointermove={drag}
  onpointerup={release}
  onpointercancel={release}
  onclick={tap}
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

  {#if coming}<Ring {lang} after={1500} />{:else if stalled && !paused}<Wait {lang} />{/if}

  {#if status}<Status {status} />{/if}

  <div class="hud" class:hidden={!shown || shown === 'list'}>
    <div class="shade"></div>
    <div class="top">
      <button type="button" class="exit round lit" tabindex="-1" aria-label={translate(lang, 'player.back')} onclick={onClose}><Icon name="back" /></button>
      <span class="clock t-tabular">{clock(lang, now)}</span>
    </div>

    <div class="panel">
      {@render logo(current)}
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
      <button type="button" class="channels round lit" tabindex="-1" aria-label={say(lang, 'live.channels')} onclick={() => (shown = 'list')}>
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 6.5h.01M4 12h.01M4 17.5h.01M9 6.5h11M9 12h11M9 17.5h11" /></svg>
      </button>
      <button type="button" class="round lit" tabindex="-1" bind:this={keep} onclick={favour}>
        {@render star(current.favourite)}
        <span class="name">{say(lang, current.favourite ? 'live.drop' : 'live.keep')}</span>
      </button>
    </div>
  </div>

  {#if shown === 'list' && channels.length}
    <div class="list" bind:this={list}>
      <Channels {lang} {channels} current={current.id} {now} over onPick={(c) => go(c.id, 0)} />
      <button type="button" class="exit round glass-raised" tabindex="-1" aria-label={translate(lang, 'common.back')} onclick={back}><Icon name="back" /></button>
    </div>
  {/if}
</div>

<style>
  .player-root {
    position: fixed;
    inset: 0;
    z-index: 100;
    background: #000;
    overflow: hidden;
    outline: none;
    touch-action: none;
    animation: appear var(--dur-overlay-out) ease-out;
    --head: var(--overscan);
    --foot: 4rem;
    /* what the summary takes at the foot: four lines and the space over them */
    --under: 11.5rem;
    /* and the buttons beside the name */
    --beside: 8rem;
  }

  video {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    background: #000;
  }

  .hud,
  .list {
    position: absolute;
    inset: 0;
  }

  .hud {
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

  .top,
  .list .exit {
    position: absolute;
    top: var(--head);
    left: var(--gutter);
  }

  .top {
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

  /* a remote has keys for the way out and for the list */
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

  .panel > :global(.tile) {
    width: 11rem;
    height: 6.6rem;
    padding: 0.75rem 1rem;
    border-radius: var(--radius-poster);
    font-size: 2.5rem;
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
    /* clear of the bar by the name under them */
    bottom: calc(var(--foot) + 8.25rem);
    display: flex;
    gap: 1rem;
  }

  .icons .round {
    --icon: 3.25rem;
    /* its name under it stays the size it is */
    --focus-wide: 1;
    position: relative;
    width: 6.25rem;
    height: 6.25rem;
  }

  .channels svg {
    width: var(--icon);
    height: var(--icon);
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
  }

  .name {
    position: absolute;
    top: calc(100% + 0.625rem);
    right: 0;
    font-size: 1.75rem;
    font-weight: 500;
    line-height: 1;
    white-space: nowrap;
    color: var(--white);
    opacity: 0;
    transition: opacity var(--dur-focus) ease-out;
  }

  :focus-visible > .name {
    opacity: 1;
  }

  .list {
    --in: 1.5rem;
    background: linear-gradient(to right, rgb(var(--ink) / 0.94), rgb(var(--ink) / 0.86) 60rem, rgb(var(--ink) / 0.36) 74rem, rgb(var(--ink) / 0.1) 86rem, transparent 100rem);
    animation: appear var(--dur-overlay-out) ease-out;
  }

  /* scrolled whole from edge to edge, with room for a row to grow under the remote */
  .list > :global(.over) {
    width: min(100%, 60rem);
    padding: var(--overscan) var(--in) var(--overscan) calc(var(--gutter) - 1rem);
  }

  .pointed .list > :global(.over) {
    padding-top: calc(var(--head) + 5rem);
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
      --foot: calc(2.4rem + env(safe-area-inset-bottom));
      --under: 14.5rem;
      --beside: 0rem;
    }

    .panel {
      column-gap: 1.4rem;
    }

    .panel > :global(.tile) {
      width: 7.5rem;
      height: 4.8rem;
      padding: 0.5rem 0.75rem;
      font-size: 1.8rem;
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

    .list {
      background: rgb(var(--ink) / 0.9);
    }

    .list > :global(.over) {
      padding-left: var(--gutter);
    }
  }
</style>
