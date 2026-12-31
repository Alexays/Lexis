<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import ChannelLogo, { tints } from '../components/ChannelLogo.svelte';
  import Icon from '../components/Icon.svelte';
  import LiveFall from '../components/LiveFall.svelte';
  import LiveGuide from '../components/LiveGuide.svelte';
  import LiveHours from '../components/LiveHours.svelte';
  import LivePicture, { airing, pictureOf } from '../components/LivePicture.svelte';
  import Status from '../components/Status.svelte';
  import { api } from '../lib/api.ts';
  import { screenRead } from '../lib/focus.ts';
  import { fitDisplay } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import { clock, say } from '../lib/liveWords.ts';
  import type { Channel, Lang, LiveAim, LiveList, Programme } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    onPlay: (channel: Channel) => void;
    /** A channel has the screen: the list is read again once it is left. */
    playing: boolean;
    /** The channel going on behind the screen, muted. */
    behind: Channel | null;
    /** Where it opens its guide; by default it opens on what is featured. */
    start?: LiveAim;
    /** Asks for one there, or for none. */
    onPreview: (channel: Channel | null) => void;
  }

  let { lang, onPlay, playing, behind, start, onPreview }: Props = $props();

  let list = $state.raw<LiveList | null>(null);
  let failed = $state(false);
  let now = $state(Date.now() / 1000);
  let hidden = $state(document.hidden);
  let tab = $state<'featured' | 'all'>(untrack(() => (start ? 'all' : 'featured')));
  // where the guide takes the remote
  let aim = $state.raw<LiveAim | null>(untrack(() => start ?? null));

  const narrow = new MediaQuery('max-width: 900px');
  // a finger or a mouse rests on nothing: it gets the pictures alone
  const points = matchMedia('(any-pointer: fine), (any-pointer: coarse)').matches;

  // when the list is to be read again, in unix seconds
  let due = 0;
  let shown = false;
  // only the last answer asked for is heard, and none that a channel kept since is not in
  let asks = 0;

  async function read(wait = false) {
    const ask = ++asks;
    due = Infinity;
    const res = await api.live(wait).catch(() => null);
    if (ask !== asks) return;
    failed = !res && !list;
    due = 0;
    if (res) {
      list = res;
      now = Date.now() / 1000;
      // the channels proposed without any kept: those with something to see first, for as long as the screen is there
      if (!proposed.length) {
        const seen = res.channels.filter((c) => c.now?.picture);
        const told = res.channels.filter((c) => c.now && !c.now.picture);
        proposed = [...seen, ...told, ...res.channels.filter((c) => !c.now)].slice(0, MOST).map((c) => c.id);
      }
    }
    if (!shown) return;
    if (returning) void follow(behind?.id ?? list?.last);
    if (!res) return;
    if (res.guide === 'loading') void read(true);
    else due = res.until ?? Infinity;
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

  let guide = $derived(list?.guide);
  let tells = $derived(!!list?.channels.some((c) => c.now || c.next));
  // the first guide: one read again leaves the one before in its place
  let awaited = $derived(guide === 'loading' && !tells);

  const MOST = 12;
  let byId = $derived(new Map(list?.channels.map((c) => [c.id, c])));
  let mine = $derived(list?.channels.filter((c) => c.favourite) ?? []);
  let proposed = $state.raw<string[]>([]);
  let first = $derived(mine.length ? mine : proposed.flatMap((id) => byId.get(id) ?? []));

  // The evening's programme is the first long enough that starts between 20:40 and 22:30, unless it did an hour ago.
  let evening = $derived(new Date(now * 1000).setHours(20, 40, 0, 0) / 1000);
  const EVENING = 110 * 60;
  const LONG = 40 * 60;
  const LATE = 60 * 60;
  let sought = $derived(
    [...first, ...(list?.channels ?? []).filter((c) => !first.includes(c)).slice(0, 60)].slice(0, 60).map((c) => c.id).join(),
  );
  let evenings = $state.raw<Record<string, Programme[]>>({});
  $effect(() => {
    // the guide that has just come tells more
    void guide;
    if (!sought) return;
    let live = true;
    api.liveGuide(sought.split(','), evening, evening + EVENING).then(({ channels }) => live && (evenings = channels), () => {});
    return () => {
      live = false;
    };
  });
  let tonight = $derived.by(() => {
    const found: { channel: Channel; later: Programme }[] = [];
    for (const id of sought.split(',')) {
      const later = evenings[id]?.find((p) => p.start >= Math.max(evening, now - LATE) && p.start <= evening + EVENING && p.stop - p.start >= LONG);
      const channel = byId.get(id);
      if (later && channel && found.push({ channel, later }) === MOST) break;
    }
    return found;
  });

  // where the remote stands: a channel, and its programme when that one is to come
  let stood = $state.raw<{ id: string; later: Programme | null } | null>(null);
  let told = $derived(byId.get(stood?.id ?? (tab === 'all' && list?.last || first[0]?.id)) ?? list?.channels[0]);
  let later = $derived(stood?.later && now < stood.later.start ? stood.later : null);
  let programme = $derived(later ?? (told ? airing(told, now).on : null));

  // The player left puts the remote back where it was: the channel it was left on is told of, and the remote goes to it
  // once the list is read again. It opens on the one watched last in the same way.
  let returning = true;
  $effect(() => {
    if (playing) returning = true;
    else if (returning) untrack(() => behind && (stood = { id: behind.id, later: null }));
  });

  // to its card, else to the guide, where every channel is
  async function follow(id: string | null | undefined) {
    returning = false;
    if (!id) return;
    if (tab === 'featured') {
      await tick();
      const from = document.activeElement as HTMLElement;
      if (!rows?.contains(from) || from.dataset.channel === id) return;
      const card = rows.firstElementChild?.querySelector<HTMLElement>(`[data-channel="${id}"]`);
      card?.focus({ preventScroll: true });
      card?.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
      if (card || !behind) return;
    }
    aim = { id, start: now };
    tab = 'all';
  }

  function stand(channel: Channel, on: Programme | null) {
    if (returning && behind) return;
    stood = { id: channel.id, later: on && now < on.start ? on : null };
  }

  // The picture, and what the programme tells, come once the remote is still.
  const STILL = 150;
  let toldId = $derived(told?.id);
  let src = $derived(told ? pictureOf(told, programme) : null);
  let rested = $state('');
  // one coming in fades over the one it replaces, which goes once covered
  let pictures = $state.raw<{ src: string; seen?: boolean }[]>([]);
  let ready = $state.raw<{ src: string } | null>(null);
  $effect(() => {
    const [id, picture] = [toldId, src];
    if (!id) return;
    const still = setTimeout(
      () => {
        rested = id;
        if (!picture) clear();
        else {
          const last = pictures.at(-1);
          if (picture !== last?.src) pictures = [...pictures.filter((p) => p.seen), { src: picture }];
          // back on it while it was fading out
          else if (last.seen) ready = last;
        }
      },
      untrack(() => rested) ? STILL : 0,
    );
    return () => clearTimeout(still);
  });

  // the one shown fades out, and one still loading is given up
  function clear() {
    pictures = pictures.filter((p) => p.seen).slice(-1);
    ready = null;
  }

  let about = $state.raw<{ id: string; programmes: (Programme & { summary: string | null })[] }>();
  $effect(() => {
    void guide;
    const id = rested;
    if (!id || narrow.current && tab === 'all') return;
    let live = true;
    api.liveProgrammes(id).then(({ programmes }) => live && (about = { id, programmes }), () => {});
    return () => {
      live = false;
    };
  });
  let summary = $derived(about?.id === toldId ? about?.programmes.find((p) => p.start === programme?.start)?.summary : null);

  // a television left alone goes to its screen saver, which a video going on holds off
  const ALONE = 5 * 60_000;
  let alone = $state(false);
  $effect(() => {
    if (points || playing || hidden) return;
    let left = 0;
    const pressed = () => {
      alone = false;
      clearTimeout(left);
      left = window.setTimeout(() => (alone = true), ALONE);
    };
    pressed();
    // the guide keeps its arrows to itself
    window.addEventListener('keydown', pressed, true);
    return () => {
      clearTimeout(left);
      window.removeEventListener('keydown', pressed, true);
    };
  });

  // The channel itself takes the place of its picture once the remote has rested a second on it.
  const RESTS = 1000;
  $effect(() => {
    if ((hidden || alone) && !playing) onPreview(null);
    if (points || playing || hidden || alone || !stood) return;
    const { id } = stood;
    untrack(() => {
      if (!behind || behind.id === id) return;
      // the picture under it is the one of the channel left
      pictures = [];
      ready = null;
      onPreview(null);
    });
    const rests = setTimeout(() => told && !later && behind?.id !== id && onPreview(told), RESTS);
    return () => clearTimeout(rests);
  });
  $effect(() => () => onPreview(null));

  let said = $state('');
  let quiet = 0;

  // Select held on a channel, a finger held on it or the other button of a mouse
  function held(e: Event) {
    const id = (e.target as Element).closest<HTMLElement>('[data-channel]')?.dataset.channel;
    const channel = list?.channels.find((c) => c.id === id);
    if (!channel) return;
    e.preventDefault();
    keep(channel);
  }

  function keep({ id, name, favourite }: Channel) {
    asks++;
    said = say(lang, favourite ? 'live.dropped' : 'live.kept', { name });
    clearTimeout(quiet);
    quiet = window.setTimeout(() => (said = ''), 1800);
    void api.liveFavourite(id, !favourite).catch(() => {}).then(() => read());
  }

  function pick(channel: Channel, to: Programme | null) {
    if (!to || to.start <= now) return onPlay(channel);
    aim = { id: channel.id, start: to.start };
    tab = 'all';
  }

  function show(next: typeof tab) {
    aim = null;
    tab = next;
  }

  let rows = $state<HTMLElement>();
</script>

<svelte:document onvisibilitychange={() => (hidden = document.hidden)} />

{#snippet row(name: string, cards: { channel: Channel; later: Programme | null }[], kept = false)}
  <section>
    <h2 class="t-row-title">{#if kept}<Icon name="star" />{/if}{name}</h2>
    <div class="rail" data-rail data-focus-section>
      {#each cards as { channel, later }, i (channel.id)}
        {@const { on } = airing(channel, now)}
        {@const of = later ?? on}
        <!-- svelte-ignore a11y_autofocus -->
        <button
          type="button"
          class="card"
          data-channel={channel.id}
          autofocus={!later && i === 0}
          aria-label={[channel.name, of?.title, later && clock(lang, later.start)].filter(Boolean).join(', ')}
          onclick={() => pick(channel, later)}
          onfocus={() => stand(channel, of)}
        >
          <span class="leans">
            <LivePicture {channel} programme={of} now={later ? undefined : now} title={of?.title ?? channel.name} hour={later ? clock(lang, later.start) : undefined} />
          </span>
        </button>
      {/each}
    </div>
  </section>
{/snippet}

<div class="live-screen" class:all={tab === 'all'} role="none" use:screenRead={!list && !failed} oncontextmenu={held}>
  {#if failed}
    <p class="t-label note">{translate(lang, 'common.notLoaded')}</p>
  {:else if !list}
    <p class="t-label note late">{translate(lang, 'common.loading')}</p>
  {:else if told}
    <nav data-focus-section="current">
      {#each ['featured', 'all'] as const as name (name)}
        <button type="button" class="tab lit" aria-current={tab === name || undefined} onclick={() => show(name)}><span>{say(lang, `live.${name}`)}</span></button>
      {/each}
    </nav>

    {#if tab === 'featured' || !narrow.current}
      <div class="behind" style:--own={tints.get(rested)?.own} aria-hidden="true">
        {#each pictures as picture (picture)}
          <img
            src={picture.src}
            alt=""
            crossorigin="anonymous"
            class:in={!!ready && pictures.indexOf(picture) <= pictures.indexOf(ready)}
            onload={(e) => void (e.currentTarget as HTMLImageElement).decode().catch(() => {}).then(() => pictures.includes(picture) && (ready = Object.assign(picture, { seen: true })))}
            onerror={clear}
            ontransitionend={() => (pictures = pictures.slice(pictures.indexOf(picture) + (ready ? 0 : 1)))}
          />
        {/each}
        <LiveFall />
      </div>

      {#key tab}
        <div class="hero">
          <p class="who"><ChannelLogo channel={told} /><span class="number t-tabular">{told.number}</span>{#if programme}<span class="name">{told.name}</span>{/if}</p>
          <h1 class="t-display" use:fitDisplay={programme?.title ?? told.name}>{programme?.title ?? told.name}</h1>
          {#if later}
            <p class="time t-tabular">{say(lang, 'live.span', { from: clock(lang, later.start), to: clock(lang, later.stop) })}</p>
          {:else if programme}
            <p class="time"><LiveHours {lang} {programme} {now} /></p>
          {:else}
            <p class="time">{awaited ? say(lang, 'live.guideLoading') : say(lang, 'live.untold')}</p>
          {/if}
          <p class="summary">{#key summary}<span>{summary}</span>{/key}</p>
        </div>
      {/key}
    {:else if awaited}
      <p class="t-label late" role="status">{say(lang, 'live.guideLoading')}</p>
    {/if}

    {#if tab === 'all'}
      <LiveGuide {lang} channels={list.channels} last={list.last} {guide} guided={tells || awaited} {now} {aim} narrow={narrow.current} {points} onPick={onPlay} onStand={stand} onKeep={keep} />
    {:else}
      <div class="rows" bind:this={rows}>
        {@render row(say(lang, mine.length ? 'live.mine' : tells ? 'live.onNow' : 'live.channels'), first.map((channel) => ({ channel, later: null })), mine.length > 0)}
        {#if tonight.length}{@render row(say(lang, 'live.tonight'), tonight)}{/if}
      </div>
    {/if}
  {/if}
</div>

{#if said}<div class="said"><Status status={{ text: said }} /></div>{/if}

<style>
  .live-screen {
    /* where the rows stand: their two bands fill the foot of the screen */
    --rows: max(31.25rem, calc(100vh - 36.25rem));
    --disc: 5.25rem;
    min-height: 100vh;
  }

  .all {
    --rows: 19.75rem;
    --disc: 4.5rem;
  }

  .note {
    margin: 0;
    padding: calc(var(--nav-height) + 3.5rem) var(--gutter);
  }

  /* as wide as the bar over it: up and down go through it from anywhere */
  nav {
    position: absolute;
    top: calc(var(--pill-top) + var(--pill-height) + 1rem);
    left: 0;
    right: 0;
    z-index: 2;
    display: flex;
    justify-content: center;
    gap: 0.5rem;
    pointer-events: none;
  }

  .tab {
    padding: 0.625rem 1.25rem;
    border-radius: var(--radius-pill);
    font-size: var(--type-body);
    letter-spacing: -0.014em;
    color: var(--text-secondary);
    pointer-events: auto;
  }

  .tab span {
    display: block;
    padding-block: 0.25rem;
    border-block: 0.1875rem solid transparent;
  }

  .tab[aria-current] {
    font-weight: 600;
    color: var(--white);
  }

  .tab[aria-current] span {
    border-bottom-color: currentColor;
  }

  .behind {
    position: fixed;
    inset: 0;
    z-index: -2;
    background: radial-gradient(circle at 80% 8%, rgb(var(--own, 40 44 54) / 0.6), transparent 60%);
    /* it is there already under a channel that comes back behind the screen */
    animation: none;
  }

  img {
    position: absolute;
    top: 0;
    right: 0;
    width: 82%;
    height: 82%;
    object-fit: cover;
    opacity: 0;
    transition: opacity var(--dur-backdrop) ease-out;
  }

  .all img {
    height: 50%;
  }

  img.in {
    opacity: 1;
  }

  .hero {
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    width: calc(56rem + var(--gutter));
    height: var(--rows);
    padding: 0 0 1.75rem var(--gutter);
    pointer-events: none;
  }

  h1,
  p {
    margin: 0;
  }

  .who {
    display: flex;
    align-items: center;
    gap: 1.25rem;
    /* the bar and the tabs have the middle of the screen */
    max-width: calc(50vw - 16rem - var(--gutter));
    padding-left: 0.25rem;
    font-size: 1.75rem;
    font-weight: 600;
    white-space: nowrap;
  }

  .number {
    margin-right: -0.5rem;
    font-weight: 500;
    color: var(--text-muted);
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  h1 {
    margin-top: 2.25rem;
    white-space: nowrap;
    overflow: hidden;
    /* its line is lower than its tails */
    padding-bottom: 0.12em;
  }

  h1:global(.wrapped) {
    font-size: 3.25rem;
    white-space: normal;
    text-wrap: balance;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }

  .time {
    max-width: 36rem;
    margin-top: 1rem;
    font-size: var(--type-body);
    line-height: 2rem;
    font-weight: 500;
    color: var(--text-secondary);
  }

  .summary {
    max-width: 44rem;
    height: calc(2 * 1.45em);
    margin-top: 1.125rem;
    font-size: var(--type-body);
    line-height: 1.45;
    color: var(--text-secondary);
  }

  .summary span {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    animation: appear var(--dur-overlay-out) ease-out;
  }

  .all .hero {
    padding-bottom: 0.75rem;
  }

  .all .who {
    font-size: var(--type-body);
  }

  .all h1 {
    width: 40rem;
    margin-top: 1.125rem;
    font-size: var(--type-title);
    text-overflow: ellipsis;
  }

  .all h1:global(.wrapped) {
    display: block;
    white-space: nowrap;
  }

  .all .time {
    max-width: 28rem;
    margin-top: 0.25rem;
    font-size: var(--type-caption);
  }

  .all .summary {
    margin-top: 0.375rem;
    font-size: var(--type-caption);
    line-height: 1.35;
    height: calc(2 * 1.35em);
  }

  section + section {
    margin-top: 1.875rem;
  }

  h2 {
    --icon: 1.75rem;
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin: 0;
    padding: 0 var(--gutter);
  }

  .rail {
    display: flex;
    gap: 2rem;
    overflow-x: auto;
    /* it cuts what leaves it: room for a card ringed and leaning */
    margin-block: -1.125rem -2.25rem;
    padding: 2.25rem var(--gutter);
    scroll-padding-inline: var(--gutter);
    scrollbar-width: none;
  }

  .card {
    --disc: 3.5rem;
    flex: none;
    width: 21.5rem;
    outline: none;
    text-align: left;
  }

  .card > .leans {
    display: block;
  }

  /* told above already */
  .card:focus-visible :global(.title) {
    opacity: 0;
  }

  /* words in the bar's own place at the head of the screen would hide it */
  .said {
    position: fixed;
    inset: auto 0 var(--overscan);
    z-index: 41;
    height: 8rem;
    pointer-events: none;
  }

  @media (max-width: 900px) {
    .live-screen {
      --rows: 56vh;
    }

    .all {
      --rows: auto;
      padding-top: calc(var(--pill-top) + var(--pill-height) + 6rem);
    }

    .rows {
      padding-bottom: 6rem;
    }

    .hero {
      width: auto;
      padding-right: var(--gutter);
    }
  }

  /* a phone held sideways: its words stand under the tabs */
  @media (max-height: 500px) {
    .live-screen:not(.all) {
      --rows: 24.5rem;
    }

    h1 {
      margin-top: 1rem;
    }

    .summary {
      display: none;
    }
  }

  @media (max-width: 900px) and (orientation: portrait) {
    .who {
      max-width: none;
    }

    .behind {
      position: absolute;
      inset: 0 0 auto;
      height: 50vh;
    }

    img {
      width: 100%;
      height: 100%;
    }
  }

  @media (max-width: 600px) {
    nav {
      top: calc(var(--pill-top) + 0.5rem);
    }

    .all {
      padding-top: calc(var(--pill-top) + 5.5rem);
    }

    .card {
      width: 22rem;
    }

    .rail {
      gap: 1.25rem;
    }

    .rows {
      padding-bottom: var(--level-foot);
    }
  }
</style>
