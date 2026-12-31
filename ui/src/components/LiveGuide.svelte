<script module lang="ts">
  import type { Channel, ProgrammeGenre } from '../lib/types.ts';

  const GENRES: Record<ProgrammeGenre, RegExp> = {
    film: /\b(films?|movies?|cine|cinema)\b/,
    series: /\bseries?\b/,
    sport: /\bsports?\b/,
    kids: /\b(jeunesse|enfants?|kids?|children|cartoons?)\b/,
    news: /\b(infos?|informations?|news|actualites?)\b/,
  };

  // what the name of each group says
  const groups = new Map<string, ProgrammeGenre[]>();
  function isOf(channel: Channel, genre: ProgrammeGenre): boolean {
    if (channel.now?.genre === genre) return true;
    if (!channel.group) return false;
    let said = groups.get(channel.group);
    if (!said) {
      const words = channel.group.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
      said = (Object.keys(GENRES) as ProgrammeGenre[]).filter((g) => GENRES[g].test(words));
      groups.set(channel.group, said);
    }
    return said.includes(genre);
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import { api } from '../lib/api.ts';
  import { clock, say } from '../lib/liveWords.ts';
  import type { GuideState, Lang, LiveAim, Programme } from '../lib/types.ts';
  import ChannelLogo from './ChannelLogo.svelte';
  import Icon from './Icon.svelte';
  import { airing, gone, missed, pictureOf } from './LivePicture.svelte';

  interface Props {
    lang: Lang;
    channels: Channel[];
    /** The channel watched last, where the remote starts. */
    last: string | null;
    guide?: GuideState;
    /** Something is told of a channel, or is about to be: the hours are drawn. */
    guided: boolean;
    /** The time in unix seconds. */
    now: number;
    /** Where the remote is taken to, as it opens or later. */
    aim: LiveAim | null;
    /** A plain list, each channel with a star. */
    narrow: boolean;
    /** Something points at the page: the hours have buttons. */
    points: boolean;
    onPick: (channel: Channel) => void;
    onStand: (channel: Channel, programme: Programme | null) => void;
    onKeep: (channel: Channel) => void;
  }

  let { lang, channels, last, guide, guided, now, aim, narrow, points, onPick, onStand, onKeep }: Props = $props();

  let genre = $state<ProgrammeGenre | null>(null);
  let kinds = $derived((Object.keys(GENRES) as ProgrammeGenre[]).filter((g) => channels.some((c) => isOf(c, g))));
  let kind = $derived(genre && kinds.includes(genre) ? genre : null);
  let rows = $derived(kind ? channels.filter((c) => isOf(c, kind)) : channels);

  // in rem, as every length
  let height = $derived(narrow ? 8.5 : 6.5);
  let list = $state<HTMLElement>();
  let scroller = $state<HTMLElement>();
  // the row the remote is on, or was left on
  let at = $state(0);
  let from = $state(0);
  let to = $state(-1);

  // Only the rows a screen away are in the page, and those an arrow goes to, ahead of a page still scrolling.
  let near = $derived.by(() => {
    const all = new Set([at - 1, at, at + 1]);
    for (let i = from; i <= to; i++) all.add(i);
    return [...all].filter((i) => rows[i]).sort((a, b) => a - b);
  });

  function look() {
    const box = list?.getBoundingClientRect();
    if (!box?.height) return;
    const row = box.height / rows.length;
    from = Math.max(0, Math.floor((-box.top - innerHeight) / row));
    to = Math.min(rows.length - 1, Math.floor((-box.top + 2 * innerHeight) / row));
    void fill();
  }

  // The hours drawn: two, from the last half hour or from where the remote took them.
  const HALF = 1800;
  const SPAN = 4 * HALF;
  // some places are a quarter of an hour off the others
  const halfOf = (t: number) => t - ((t - new Date(t * 1000).getTimezoneOffset() * 60) % HALF);
  let base = $derived(halfOf(now));
  let moved = $state(0);
  let start = $derived(Math.max(base, moved));
  let end = $derived(start + SPAN);
  let half = $derived(Array.from({ length: 4 }, (_, i) => start + i * HALF));

  // The programmes held, and until when: more hours than are drawn, so that a step along them waits for nothing.
  const MORE = 4 * 3600;
  const AT_ONCE = 60;
  // a guide read since says otherwise, and an answer asked for before it is not kept
  let held = $derived((void guide, new SvelteMap<string, { until: number; programmes: Programme[] }>()));
  let asking = false;
  async function fill() {
    if (asking || narrow) return;
    const lacking = near.map((i) => rows[i].id).filter((id) => (held.get(id)?.until ?? 0) < end).slice(0, AT_ONCE);
    if (!lacking.length) return;
    asking = true;
    const [into, until] = [held, end + MORE];
    const got = await api.liveGuide(lacking, base, until).catch(() => null);
    asking = false;
    if (!got) return;
    for (const id of lacking) into.set(id, { until, programmes: got.channels[id] ?? [] });
    // those passed meanwhile
    void fill();
  }
  $effect(() => {
    void [near, end, held];
    void untrack(fill);
  });

  function programmesOf(channel: Channel): Programme[] {
    const all = held.get(channel.id)?.programmes;
    return all?.length ? all : ([channel.now, channel.next].filter((p) => p) as Programme[]);
  }
  const drawnOf = (channel: Channel) => programmesOf(channel).filter((p) => p.stop > start && p.start < end);

  // up and down keep the hour the remote is at, which never falls behind the time
  let hour = $state(0);
  let moment = $derived(Math.max(hour, now));
  /** The programme of a row the remote stands on; null for one that tells none. */
  let current = $derived.by(() => {
    const all = rows[at] ? drawnOf(rows[at]) : [];
    return all.find((p) => p.stop > moment) ?? all.at(-1) ?? null;
  });

  function along(way: 1 | -1) {
    const all = programmesOf(rows[at]);
    const next = current && all[all.indexOf(current) + way];
    if (!next || next.stop <= now) return;
    hour = Math.max(next.start, now);
    // past the edge the hours follow, one of them kept behind
    if (next.start >= start && Math.min(next.stop, end) - next.start >= Math.min(HALF, next.stop - next.start)) return;
    const from = start;
    moved = next.start <= now ? 0 : halfOf(next.start) - 2 * HALF;
    if (start !== from) glide(way);
  }

  // the hours come from the side the time goes to, no further than the gap beside the logos, on the rows seen alone
  function glide(way: 1 | -1) {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const seen = scroller!.getBoundingClientRect();
    for (const e of scroller!.parentElement!.querySelectorAll('.hours, .cells')) {
      const { top, bottom } = e.getBoundingClientRect();
      if (e.matches('.cells') && (bottom < seen.top || top > seen.bottom)) continue;
      e.animate([{ transform: `translateX(${way * 1.75}rem)`, opacity: 0.3 }, {}], { duration: 250, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' });
    }
  }

  // what stood under the remote, for it to follow: the channel, whatever its place becomes
  let id = untrack(() => aim?.id ?? last);
  let drift = 0;
  $effect.pre(() => {
    const all = rows;
    untrack(() => {
      const i = all.findIndex((c) => c.id === id);
      // one a chip took away leaves the place to the next number
      const number = i < 0 && channels.find((c) => c.id === id)?.number;
      const next = i < 0 ? Math.max(0, all.findIndex((c) => c.number >= (number || 0))) : i;
      drift = list && i >= 0 ? i - at : 0;
      at = next;
      id = all[next]?.id;
    });
  });
  $effect(() => {
    void rows;
    if (drift && list) (narrow ? window : scroller!).scrollBy({ top: (drift * list.clientHeight) / rows.length, behavior: 'instant' });
    look();
  });

  $effect.pre(() => {
    const to = aim;
    if (!to) return;
    untrack(() => {
      hour = to.start;
      moved = to.start > base + SPAN - HALF ? halfOf(to.start) - 2 * HALF : 0;
      if (!rows.some((c) => c.id === to.id)) genre = null;
      const i = rows.findIndex((c) => c.id === to.id);
      if (i >= 0) [at, id] = [i, to.id];
    });
  });

  // The remote follows the cell it stands on: taken there by a key, or as the programme it was on ended.
  let inside = false;
  let place = $derived(`${rows[at]?.id} ${current?.start}`);
  $effect.pre(() => {
    void place;
    inside = !!list?.contains(document.activeElement);
  });
  let before = -1;
  $effect(() => {
    void place;
    untrack(follow);
  });

  function follow() {
    const opens = before < 0;
    const steps = Math.abs(at - before);
    before = at;
    id = rows[at]?.id ?? id;
    const cell = list?.querySelector<HTMLElement>('[aria-current]');
    if (!cell || !list || !scroller) return;
    if (inside || (opens && aim)) cell.focus({ preventScroll: true });
    if (!inside && !steps) return;
    // from afar at once, never through the thousands between
    const still = opens || steps > 12 || matchMedia('(prefers-reduced-motion: reduce)').matches;
    const behavior = still ? 'instant' : 'smooth';
    if (narrow) cell.scrollIntoView({ block: 'nearest', behavior });
    else {
      // whole rows under the hours, one of them over and one under that of the remote
      const row = list.clientHeight / rows.length;
      const whole = Math.floor(scroller.clientHeight / row);
      const top = opens ? at - Math.floor(whole / 2) : Math.round(scroller.scrollTop / row);
      scroller.scrollTo({ top: Math.min(at - 1, Math.max(at + 2 - whole, top)) * row, behavior });
    }
    if (still) look();
  }

  function onKeyDown(e: KeyboardEvent) {
    const page = Math.max(1, Math.floor((((scroller?.clientHeight || innerHeight) / list!.clientHeight) * rows.length)) - 1);
    const way = { ArrowUp: -1, ArrowDown: 1, PageUp: -page, PageDown: page }[e.key];
    if (way) {
      if (narrow && e.key.startsWith('Arrow')) return;
      const next = Math.max(0, Math.min(rows.length - 1, at + way));
      // over the first row are the genres
      if (next === at && e.key === 'ArrowUp') return;
      at = next;
    } else if (!narrow && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) along(e.key === 'ArrowLeft' ? -1 : 1);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }

  function stand(i: number, p: Programme | null) {
    if (i !== at || p !== current) {
      at = i;
      hour = p ? Math.max(p.start, now) : hour;
    }
    onStand(rows[i], p);
  }

  const x = (t: number) => (100 * (Math.max(start, Math.min(end, t)) - start)) / SPAN;
  // room for a picture beside the words
  const WIDE = 17;
</script>

<svelte:window onscrollcapture={look} onresize={look} />

<div class="guide" class:narrow style:--digits={`${rows.at(-1)?.number ?? ''}`.length}>
  <div class="chips" data-focus-section="current">
    {#if kinds.length}
      {#each [null, ...kinds] as g (g)}
        <button type="button" class="chip" class:active={kind === g} aria-current={kind === g || undefined} onclick={() => (genre = g)}>{say(lang, `live.genre.${g ?? 'all'}`)}</button>
      {/each}
    {/if}
    {#if points && !narrow && guided}
      <span class="steps">
        <button type="button" class="round lit" tabindex="-1" disabled={start === base} aria-label={say(lang, 'live.earlier')} onclick={() => (moved = start - 2 * HALF)}><Icon name="back" /></button>
        <button type="button" class="round lit" tabindex="-1" aria-label={say(lang, 'live.later')} onclick={() => (moved = start + 2 * HALF)}><Icon name="next" /></button>
      </span>
    {/if}
  </div>

  {#if !narrow && guided}
    <div class="hours t-tabular">
      <!-- the mark of the time covers the hour it is close to -->
      {#each half as t (t)}{#if Math.abs(t - now) > 480}<span style:left={`${x(t)}%`}>{clock(lang, t)}</span>{/if}{/each}
      {#if start === base}<strong style:left={`${x(now)}%`}>{clock(lang, now)}</strong>{/if}
    </div>
  {/if}

  <div class="scroller" bind:this={scroller}>
    <div class="list" role="none" data-focus-section="current" style:height={`${rows.length * height}rem`} bind:this={list} onkeydown={onKeyDown}>
      {#each near as i (rows[i].id)}
        {@const channel = rows[i]}
        <div class="line" style:top={`${i * height}rem`} style:height={`${height}rem`}>
          {#if narrow}
            {@const { on, then } = airing(channel, now)}
            <button type="button" class="row lit" data-channel={channel.id} aria-current={i === at || undefined} onclick={() => onPick(channel)} onfocus={() => stand(i, on)}>
              <span class="number t-tabular">{channel.number}</span>
              <ChannelLogo {channel} />
              <span class="words">
                {#if on}<small>{channel.name}</small>{/if}
                <strong>{on?.title ?? channel.name}</strong>
                {#if guided && !on && !then}<small>{say(lang, 'live.untold')}</small>{/if}
                {#if on}<span class="bar"><span style:width={`${gone(on, now)}%`}></span></span>{/if}
                {#if then}<small>{say(lang, 'live.next', { title: then.title })}</small>{/if}
              </span>
            </button>
            <button type="button" class="keep round lit" class:kept={channel.favourite} aria-label={say(lang, channel.favourite ? 'live.drop' : 'live.keep')} onclick={() => onKeep(channel)}>
              <Icon name="star" />
            </button>
          {:else}
            <span class="number t-tabular">{channel.number}{#if channel.favourite}<Icon name="star" />{/if}</span>
            <ChannelLogo {channel} />
            <div class="cells">
              {#each drawnOf(channel) as p (p.start)}
                {@const wide = x(p.stop) - x(p.start)}
                {@const on = p.start <= now && now < p.stop}
                {@const src = on && wide > WIDE ? pictureOf(channel, p) : null}
                <button
                  type="button"
                  class="cell"
                  class:on
                  class:past={p.stop <= now}
                  class:slight={wide < 4}
                  style:left={`${x(p.start)}%`}
                  style:width={p.stop < end ? `calc(${wide}% - var(--gap))` : `${wide}%`}
                  data-channel={channel.id}
                  tabindex={i === at && p === current ? 0 : -1}
                  aria-current={(i === at && p === current) || undefined}
                  onclick={() => onPick(channel)}
                  onfocus={() => stand(i, p)}
                >
                  {#if src}<img {src} alt="" crossorigin="anonymous" loading="lazy" decoding="async" onerror={() => missed(src)} />{/if}
                  <span class="words">
                    <strong>{p.title}</strong>
                    <small class="t-tabular">
                      {on ? say(lang, 'live.until', { time: clock(lang, p.stop) }) : p.stop > end ? clock(lang, p.start) : say(lang, 'live.span', { from: clock(lang, p.start), to: clock(lang, p.stop) })}
                    </small>
                  </span>
                </button>
              {:else}
                <button
                  type="button"
                  class="cell"
                  style:left="0"
                  style:width="100%"
                  data-channel={channel.id}
                  tabindex={i === at ? 0 : -1}
                  aria-current={i === at || undefined}
                  onclick={() => onPick(channel)}
                  onfocus={() => stand(i, null)}
                >
                  <span class="words"><strong>{channel.name}</strong>{#if guided}<small>{say(lang, 'live.untold')}</small>{/if}</span>
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/each}
    </div>
  </div>
</div>

<style>
  .guide {
    --gap: 0.5rem;
    --disc: 3.875rem;
    /* the numbers and the logos, before the hours */
    --lead: calc(var(--digits) * 1.125rem + var(--disc) + 3.25rem);
    display: flex;
    flex-direction: column;
    height: calc(100vh - 19.75rem);
    padding-left: var(--gutter);
    background: linear-gradient(transparent, rgb(var(--ink)) 9rem);
  }

  .chips {
    flex: none;
    display: flex;
    align-items: center;
    gap: 0.75rem;
    min-height: 1rem;
    margin-bottom: 1.25rem;
  }

  .chip {
    padding: 0.625rem 1.5rem;
  }

  .chip.active {
    background: rgb(255 255 255 / 0.3);
  }

  .steps {
    display: flex;
    gap: 0.75rem;
    margin-left: auto;
    padding-right: var(--gutter);
  }

  .steps .round {
    --icon: 1.375rem;
    display: grid;
    place-items: center;
    width: 3.5rem;
    height: 3.5rem;
    border-radius: 50%;
    background: var(--glass), rgb(var(--ink) / 0.55);
  }

  .steps :disabled {
    opacity: 0.42;
  }

  .hours {
    flex: none;
    position: relative;
    height: 2rem;
    margin: 0 var(--inset-side) 0.625rem var(--lead);
    font-size: 1.4375rem;
    line-height: 2rem;
    color: var(--text-muted);
  }

  .hours > * {
    position: absolute;
  }

  .hours strong {
    padding: 0 0.625rem;
    border-radius: var(--radius-badge);
    background: var(--white);
    font-weight: 700;
    color: var(--on-white);
  }

  .scroller {
    flex: 1;
    min-height: 0;
    /* room for a cell grown at its start */
    margin-left: -1rem;
    padding: 0 0 var(--inset-bottom) 1rem;
    overflow: hidden auto;
    overscroll-behavior: contain;
    scrollbar-width: none;
  }

  .list {
    position: relative;
    /* its rows are held in place by hand */
    overflow-anchor: none;
  }

  .line {
    position: absolute;
    left: 0;
    right: 0;
    display: flex;
    align-items: center;
    padding-bottom: 0.625rem;
  }

  .number {
    --icon: 1.125rem;
    position: relative;
    flex: none;
    width: calc(var(--digits) * 1.125rem);
    margin-right: 1.5rem;
    font-size: 1.75rem;
    font-weight: 600;
    text-align: right;
    color: var(--text-secondary);
  }

  /* a channel kept, under its number, which stays level with the others */
  .number :global(svg) {
    position: absolute;
    top: 100%;
    right: 0;
  }

  .cells {
    position: relative;
    flex: 1;
    align-self: stretch;
    margin: 0 var(--inset-side) 0 1.75rem;
  }

  .cell {
    --press: 0.98;
    position: absolute;
    top: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.5rem;
    border-radius: 1rem;
    background: rgb(255 255 255 / 0.08);
    text-align: left;
    outline: none;
    overflow: hidden;
  }

  .on {
    background: rgb(255 255 255 / 0.17);
  }

  .past {
    opacity: 0.45;
  }

  .slight .words {
    visibility: hidden;
  }

  .cell:is(:focus-visible, .remote :focus):not(#_) {
    background: var(--white);
    color: var(--on-white);
    box-shadow: 0 1.25rem 3.125rem rgb(0 0 0 / 0.42);
    opacity: 1;
    z-index: 1;
  }

  .cell img {
    flex: none;
    height: 100%;
    aspect-ratio: 16 / 9;
    border-radius: 0.625rem;
    object-fit: cover;
  }

  .words {
    flex: 1;
    min-width: 0;
    padding: 0 0.625rem;
  }

  .words > :is(strong, small) {
    display: block;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .words strong {
    font-size: 1.5625rem;
    font-weight: 500;
    line-height: 1.24;
    letter-spacing: -0.014em;
  }

  .cell:focus-visible strong {
    font-weight: 600;
  }

  .words small {
    font-size: var(--type-caption);
    line-height: 1.3;
    opacity: 0.8;
  }

  .narrow {
    --disc: 4.5rem;
    height: auto;
    padding: 0 var(--gutter) calc(var(--s40) + var(--grid-run-out));
    background: none;
  }

  .narrow .chips {
    margin-inline: calc(-1 * var(--gutter));
    padding-inline: var(--gutter);
    overflow-x: auto;
    scrollbar-width: none;
  }

  .narrow .chip {
    flex: none;
  }

  .narrow .scroller {
    overflow: visible;
  }

  .narrow .line {
    padding: 0;
  }

  .narrow .number {
    margin-right: 1.25rem;
    font-size: var(--type-label);
    color: var(--text-muted);
  }

  .row {
    --focus-wide: 1.015;
    flex: 1;
    min-width: 0;
    height: calc(100% - 0.5rem);
    display: flex;
    align-items: center;
    margin-left: -0.75rem;
    padding: 0 0.75rem;
    border-radius: var(--radius-row);
    text-align: left;
    scroll-margin-block: 8.5rem 12rem;
  }

  .row .words {
    padding: 0 0 0 1.5rem;
  }

  .bar {
    display: block;
    height: 0.3125rem;
    margin: 0.375rem 0;
    border-radius: 0.1875rem;
    background: rgb(128 132 142 / 0.45);
    overflow: hidden;
  }

  .bar span {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: currentColor;
  }

  .keep {
    --icon: 2rem;
    flex: none;
    width: 4.5rem;
    height: 4.5rem;
    margin-right: -1rem;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }

  .kept {
    color: var(--white);
  }

  .keep:not(.kept) :global(svg) {
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
  }

  @media (max-width: 600px) {
    .narrow {
      padding-bottom: var(--level-foot);
    }
  }
</style>
