<script lang="ts">
  import { MediaQuery } from 'svelte/reactivity';
  import Channels, { airing, gone, logo, star } from '../components/Channels.svelte';
  import { api } from '../lib/api.ts';
  import { screenRead } from '../lib/focus.ts';
  import { translate } from '../lib/i18n.ts';
  import { clock, say } from '../lib/liveWords.ts';
  import type { Channel, Lang, LiveList, Programme } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    onPlay: (channel: Channel) => void;
    /** A channel has the screen: the list is read again once it is left. */
    playing: boolean;
  }

  let { lang, onPlay, playing }: Props = $props();

  let list = $state.raw<LiveList | null>(null);
  let failed = $state(false);
  let now = $state(Date.now() / 1000);
  let hidden = $state(document.hidden);

  // beside the list, one channel at length: a remote keeps it from there, a pointer or a finger from its row
  const wide = new MediaQuery('min-width: 901px');
  const points = matchMedia('(any-pointer: fine), (any-pointer: coarse)').matches;
  let restedId = $state('');
  let keepButton = $state<HTMLButtonElement>();

  // when the list is to be read again, in unix seconds
  let due = 0;
  let shown = false;
  // the stars pressed: an answer asked for before the last one does not hold it
  let kept = 0;

  async function read(wait = false): Promise<void> {
    due = Infinity;
    const asked = kept;
    const res = await api.live(wait).catch(() => null);
    failed = !res && !list;
    due = 0;
    if (!res) return;
    if (asked !== kept) return read();
    list = res;
    now = Date.now() / 1000;
    if (res.guide !== 'loading') due = res.until ?? Infinity;
    else if (shown) void read(true);
  }

  // a while away from the screen, in seconds
  const AWAY = 60;

  // One wake a minute while the screen is shown: what is on moves along, and the list is read again when it is due.
  $effect(() => {
    if (playing) due = 0;
    if (playing || hidden) return;
    let next = 0;
    const minute = () => {
      const at = (now = Date.now() / 1000);
      if (at >= due) void read();
      next = window.setTimeout(minute, 60_000 - (Date.now() % 60_000));
    };
    shown = true;
    minute();
    return () => {
      clearTimeout(next);
      shown = false;
      due = Math.min(due, Date.now() / 1000 + AWAY);
    };
  });

  // a star is seen to fill before its channel moves among the favourites
  const FILLED = 500;
  let moving = 0;

  function keep(channel: Channel) {
    if (!list) return;
    kept++;
    const favourite = !channel.favourite;
    list = { ...list, channels: list.channels.map((c) => (c.id === channel.id ? { ...c, favourite } : c)) };
    api.liveFavourite(channel.id, favourite).catch(() => read());
    clearTimeout(moving);
    moving = window.setTimeout(() => {
      const channels = [...list!.channels].sort((a, b) => Number(b.favourite) - Number(a.favourite) || a.number - b.number);
      list = { ...list!, channels };
    }, FILLED);
  }

  let told = $derived(list?.channels.find((c) => c.id === restedId));
  let toldId = $derived(wide.current ? told?.id : undefined);
  let guide = $derived(list?.guide);
  // the first guide: one read again leaves the one before in the rows
  let awaited = $derived(guide === 'loading' && !list?.channels.some((c) => c.now || c.next));
  let about = $state.raw<{ id: string; programmes: (Programme & { summary: string | null })[] }>();

  $effect(() => {
    // the guide that has just come tells more
    void guide;
    const id = toldId;
    if (!id) return;
    let live = true;
    api.liveProgrammes(id).then(({ programmes }) => live && (about = { id, programmes }), () => {});
    return () => {
      live = false;
    };
  });

  // more than a television's panel holds: those that do not fit whole are left out
  const AFTER = 12;

  // the star stands on no row's line, so the way to it is told
  function onKeyDown(e: KeyboardEvent) {
    if (e.key !== 'ArrowRight' || !keepButton) return;
    e.preventDefault();
    e.stopPropagation();
    keepButton.focus({ preventScroll: true });
  }
</script>

<svelte:document onvisibilitychange={() => (hidden = document.hidden)} />

<div class="live-screen" use:screenRead={!list && !failed}>
  {#if failed}
    <p class="t-label">{translate(lang, 'common.notLoaded')}</p>
  {:else if !list}
    <p class="t-label late">{translate(lang, 'common.loading')}</p>
  {:else if list.channels.length}
    {#if awaited}<p class="t-label note late" role="status">{say(lang, 'live.guideLoading')}</p>{/if}
    <div class="side" role="none" onkeydown={onKeyDown}>
      <Channels
        {lang}
        channels={list.channels}
        current={list.last}
        {now}
        onPick={onPlay}
        onRest={(channel) => (restedId = channel.id)}
        onKeep={points || !wide.current ? keep : undefined}
      />
    </div>
    {#if wide.current && told}
      {@const { on, then } = airing(told, now)}
      {@const left = about?.id === told.id ? about.programmes.filter((p) => now < p.stop) : []}
      {@const summary = left.find((p) => p.start === on?.start)?.summary}
      {@const after = on || then ? left.filter((p) => p.start >= (on?.stop ?? now)) : []}
      <aside class="panel glass-panel" class:bare={!on} data-focus-section="head">
        {#if !points}
          <button
            type="button"
            class="keep round lit"
            aria-label={say(lang, told.favourite ? 'live.drop' : 'live.keep')}
            bind:this={keepButton}
            onclick={() => keep(told)}
          >
            {@render star(told.favourite)}
          </button>
        {/if}
        <header>
          {@render logo(told)}
          {#if on}
            <div class="who">
              <h2>{told.name}</h2>
              {#if told.group}<p>{told.group}</p>{/if}
            </div>
          {/if}
        </header>
        <h1 class="t-title">{on ? on.title : told.name}</h1>
        {#if on}
          <div class="time t-tabular">
            {clock(lang, on.start)}
            <span class="bar"><span style:width={`${gone(on, now)}%`}></span></span>
            {clock(lang, on.stop)}
          </div>
        {:else if told.group}
          <p class="group">{told.group}</p>
        {/if}
        {#key about}
          {#if summary}<p class="summary">{summary}</p>{/if}
          {#if after.length}
            <h3 class="t-label">{say(lang, 'live.after')}</h3>
            <ol>
              {#each after.slice(0, AFTER) as p (p.start)}
                <li><time class="t-tabular">{clock(lang, p.start)}</time><span>{p.title}</span></li>
              {/each}
            </ol>
          {/if}
        {/key}
      </aside>
    {/if}
  {/if}
</div>

<style>
  .live-screen {
    --top: 11rem;
    position: relative;
    display: flex;
    align-items: flex-start;
    gap: var(--s64);
    padding: var(--top) var(--gutter) calc(var(--s40) + var(--grid-run-out));
  }

  .side {
    flex: 1;
    min-width: 0;
  }

  .note {
    position: absolute;
    top: calc(var(--top) - 0.75rem);
    left: calc(var(--gutter) + 1rem);
    margin: 0;
  }

  /* as tall as it can be with the bar over it, and in the middle of the screen once that one has scrolled away */
  .panel {
    --height: calc(100vh - var(--top) - var(--overscan));
    position: sticky;
    top: calc((100vh - var(--height)) / 2);
    flex: none;
    width: 38rem;
    height: var(--height);
    display: flex;
    flex-direction: column;
    padding: var(--s40);
    overflow: hidden;
  }

  header {
    display: flex;
    align-items: center;
    gap: var(--s24);
    min-height: 4.5rem;
  }

  .who {
    flex: 1;
    min-width: 0;
  }

  .keep ~ header .who {
    padding-right: calc(4.5rem + var(--s16));
  }

  .who > * {
    margin: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  h2 {
    font-size: var(--type-body);
    font-weight: 600;
    letter-spacing: -0.018em;
  }

  .who p {
    margin-top: 0.25rem;
    font-size: var(--type-label);
    color: var(--text-muted);
  }

  .keep {
    --icon: 2rem;
    position: absolute;
    top: var(--s40);
    right: var(--s40);
    width: 4.5rem;
    height: 4.5rem;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--glass-control);
  }

  h1 {
    margin: var(--s40) 0 0;
    flex: none;
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
    text-wrap: balance;
  }

  .time {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--s16);
    margin-top: var(--s16);
    font-size: var(--type-label);
    font-weight: 500;
    color: var(--text-secondary);
  }

  .bar {
    flex: 1;
    height: 0.375rem;
    border-radius: 0.1875rem;
    background: rgb(255 255 255 / 0.26);
    overflow: hidden;
  }

  .bar span {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--white);
  }

  .summary {
    flex: none;
    margin: var(--s24) 0 0;
    font-size: var(--type-caption);
    line-height: 1.4;
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-line-clamp: 5;
    line-clamp: 5;
    -webkit-box-orient: vertical;
    overflow: hidden;
    animation: appear var(--dur-overlay-out) ease-out;
  }

  h3 {
    flex: none;
    margin: var(--s40) 0 0;
    animation: appear var(--dur-overlay-out) ease-out;
  }

  /* one that does not fit whole goes to a second column, out of the panel */
  ol {
    flex: 1;
    min-height: 0;
    margin: var(--s8) 0 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-flow: column wrap;
    overflow: hidden;
    font-size: var(--type-caption);
    animation: appear var(--dur-overlay-out) ease-out;
  }

  li {
    width: 100%;
    height: 3rem;
    display: flex;
    align-items: center;
    gap: var(--s16);
  }

  li time {
    flex: none;
    min-width: 7rem;
    white-space: nowrap;
    color: var(--text-muted);
  }

  li span {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* with no guide the channel itself fills it */
  .bare {
    justify-content: center;
    text-align: center;
  }

  .bare header {
    --tile: 17.5rem;
    justify-content: center;
  }

  .group {
    margin: var(--s16) 0 0;
    font-size: var(--type-body);
    color: var(--text-secondary);
  }

  @media (max-width: 900px) {
    .live-screen {
      --top: 9.5rem;
    }
  }

  @media (max-width: 600px) {
    .live-screen {
      --top: 2.5rem;
      padding-bottom: 10rem;
    }
  }
</style>
