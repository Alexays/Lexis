<script module lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Level } from '../lib/levels.ts';
  import type { Lang } from '../lib/types.ts';
  import Icon, { type IconName } from './Icon.svelte';

  /** Words over the picture, or a level being turned, as a bar the words are the name of. */
  export interface Said {
    text: string;
    level?: number;
    icon?: IconName;
  }

  export function sayLevel(lang: Lang, way: Level, level: number): Said {
    const words = way === 'light' ? 'player.brightness' : level > 0 ? 'player.volume' : 'player.muted';
    return { text: translate(lang, words, { pct: Math.round(level * 100) }), level, icon: way === 'light' ? 'sun' : 'sound' };
  }
</script>

<script lang="ts">
  import { fade } from 'svelte/transition';

  let { status }: { status: Said } = $props();
</script>

<div
  class="status-pill glass-raised"
  role="status"
  aria-live="polite"
  aria-label={status.text}
  out:fade={{ duration: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 250 }}
>
  {#if status.icon}
    <Icon name={status.icon} />
    <span class="gauge"><span style:width={`${(status.level ?? 0) * 100}%`}></span></span>
  {:else}
    {status.text}
  {/if}
</div>

<style>
  .status-pill {
    --icon: 2.25rem;
    position: absolute;
    top: 3.5rem;
    left: 50%;
    transform: translateX(-50%);
    z-index: 19;
    display: flex;
    align-items: center;
    gap: 1.25rem;
    min-height: 4.5rem;
    padding: 0 1.75rem;
    border-radius: var(--radius-pill);
    font-size: 1.75rem;
    white-space: nowrap;
    color: var(--white);
    pointer-events: none;
    animation: appear var(--dur-overlay-out) ease-out;
  }

  .gauge {
    width: 20rem;
    height: 0.75rem;
    border-radius: 0.375rem;
    background: rgb(255 255 255 / 0.3);
    overflow: hidden;
  }

  .gauge > span {
    display: block;
    height: 100%;
    background: var(--white);
  }

  @media (max-width: 600px) {
    .status-pill {
      position: fixed;
      top: calc(env(safe-area-inset-top) + 1.8rem);
      font-size: 1.4rem;
    }
  }
</style>
