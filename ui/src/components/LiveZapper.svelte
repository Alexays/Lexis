<script lang="ts">
  import { untrack } from 'svelte';
  import { fade } from 'svelte/transition';
  import { say } from '../lib/liveWords.ts';
  import type { Channel, Lang } from '../lib/types.ts';
  import Icon from './Icon.svelte';
  import LiveHours from './LiveHours.svelte';
  import LivePicture, { airing } from './LivePicture.svelte';

  interface Props {
    lang: Lang;
    /** In the order they are zapped in, round from the last to the first. */
    channels: Channel[];
    current: Channel;
    now: number;
    /** Select is down on the channel chosen. */
    pressed: boolean;
    onPick: (channel: Channel) => void;
  }

  let { lang, channels, current, now, pressed, onPick }: Props = $props();

  // two channels on each side of the one chosen, and one more that comes or goes
  const SIDE = 3;

  // A row is a place on a wheel: it slides as the wheel turns, and a channel gone to from afar comes with all of its own.
  let index = $derived(Math.max(0, channels.findIndex((c) => c.id === current.id)));
  let turn = $state(untrack(() => index));
  let before = untrack(() => index);
  $effect.pre(() => {
    const by = index - before;
    const count = untrack(() => channels.length);
    before = index;
    turn = untrack(() => turn) + (Math.abs(by) === count - 1 && count > 2 ? -Math.sign(by) : by);
  });

  let rows = $derived(
    Array.from({ length: 2 * SIDE + 1 }, (_, i) => i - SIDE).flatMap((off) => {
      // a list shorter than the wheel shows each channel once
      const at = channels.length > 2 * SIDE ? (index + off + channels.length) % channels.length : index + off;
      const channel = off === 0 ? current : channels[at];
      return channel ? [{ key: turn + off, off, channel }] : [];
    }),
  );
</script>

<div class="zapper" transition:fade={{ duration: matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 250 }}>
  {#each rows as { key, off, channel } (key)}
    {@const { on, then } = airing(channel, now)}
    <button
      type="button"
      tabindex="-1"
      class:chosen={off === 0}
      aria-current={off === 0 || undefined}
      data-pressed={(pressed && off === 0) || undefined}
      class:gone={Math.abs(off) === SIDE}
      style:--y={Math.sign(off) * (off && 11.5 + 10 * (Math.abs(off) - 1))}
      style:opacity={[1, 0.86, 0.46, 0][Math.abs(off)]}
      onclick={() => onPick(channel)}
    >
      <span class="shot"><LivePicture {channel} programme={on} {now} /></span>
      <span class="words">
        <small><span class="number t-tabular">{channel.number}</span>{#if channel.favourite}<Icon name="star" />{/if}{on && channel.name}</small>
        <strong>{on?.title ?? channel.name}</strong>
        {#if !on}
          <small>{say(lang, 'live.untold')}</small>
        {:else if off === 0}
          <span class="time"><LiveHours {lang} programme={on} {now} /></span>
          {#if then}<small>{say(lang, 'live.next', { title: then.title })}</small>{/if}
        {/if}
      </span>
    </button>
  {/each}
</div>

<style>
  .zapper {
    /* five rows fit any height, clear of the insets */
    --unit: min(1rem, 0.018 * (100vh - var(--inset-top) - var(--inset-bottom)));
    --shot: calc(20.25 * var(--unit));
    --wide: min(48rem, 100% - 2 * var(--gutter));
    /* the others are drawn smaller, their words as much closer */
    --less: 0.74;
    position: absolute;
    inset: 0;
    background:
      linear-gradient(90deg, rgb(var(--ink) / 0.88), rgb(var(--ink) / 0.7) calc(var(--gutter) + var(--wide)), transparent calc(var(--gutter) + var(--wide) + 26rem)),
      linear-gradient(transparent 60%, rgb(var(--ink) / 0.6));
    pointer-events: none;
  }

  button {
    position: absolute;
    top: calc(50% + (var(--inset-top) - var(--inset-bottom)) / 2);
    left: var(--gutter);
    display: flex;
    align-items: center;
    gap: 1.75rem;
    width: var(--wide);
    height: calc(var(--shot) * 9 / 16);
    margin-top: calc(var(--shot) * -9 / 32);
    text-align: left;
    color: var(--white);
    transform: translateY(calc(var(--y) * var(--unit)));
    pointer-events: auto;
    transition: transform var(--dur-open) var(--ease-calm), opacity var(--dur-open) var(--ease-calm), scale var(--dur-focus) ease-out;
  }

  .gone {
    pointer-events: none;
  }

  .shot {
    --disc: 3.75rem;
    flex: none;
    width: var(--shot);
    transform: scale(var(--less));
    transform-origin: left center;
    transition: transform var(--dur-open) var(--ease-calm);
  }

  .words {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    transform: translateX(calc(var(--shot) * (var(--less) - 1)));
    transition: transform var(--dur-open) var(--ease-calm);
  }

  .chosen :is(.shot, .words) {
    transform: none;
  }

  .chosen :global(.picture) {
    outline: var(--focus-ring) solid var(--white);
    outline-offset: 0.3125rem;
    box-shadow: 0 1.875rem 4.375rem rgb(0 0 0 / 0.6);
  }

  /* its words draw it */
  .chosen :global(.picture .bar) {
    visibility: hidden;
  }

  .time,
  .time + small {
    animation: appear var(--dur-overlay-out) ease-out;
  }

  small,
  strong {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  small {
    font-size: var(--type-caption);
    color: var(--text-secondary);
  }

  strong {
    font-size: 1.75rem;
    font-weight: 600;
    letter-spacing: -0.018em;
  }

  .chosen strong {
    font-family: var(--font-display);
    font-size: var(--type-title);
    letter-spacing: -0.024em;
  }

  .number {
    margin-right: 0.625rem;
  }

  small :global(svg) {
    --icon: 0.85em;
    margin-right: 0.625rem;
  }

  .time {
    max-width: 24rem;
    margin-block: 0.25rem;
    font-size: var(--type-caption);
    font-weight: 500;
  }

  @media (max-width: 600px) {
    .zapper {
      --shot: calc(13 * var(--unit));
      background: rgb(var(--ink) / 0.6);
    }

    .shot {
      --disc: 2.75rem;
    }

    button {
      gap: 1.25rem;
    }

    strong {
      font-size: 1.6rem;
    }

    .chosen strong {
      font-size: 1.9rem;
    }
  }
</style>
