<script module lang="ts">
  // A wait can go on from one screen to the next: the ring of the second one then takes up the turn of the first.
  let turning = 0;
  let gone = -Infinity;
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import { translate } from '../lib/i18n.ts';
  import type { Lang } from '../lib/types.ts';

  /** `after` is how long, in ms, a wait lasts before it is said. */
  let { lang, after }: { lang: Lang; after: number } = $props();

  const delay = untrack(() => {
    const now = performance.now();
    if (now - gone > 100) turning = now + after;
    return turning - now;
  });
  $effect(() => () => (gone = performance.now()));
</script>

<div class="wait" role="status" aria-label={translate(lang, 'common.loading')} style:animation-delay={`${delay}ms`}></div>

<style>
  .wait {
    position: absolute;
    top: calc(50% - 2.5rem);
    left: calc(50% - 2.5rem);
    width: 5rem;
    height: 5rem;
    border: 0.375rem solid rgb(255 255 255 / 0.25);
    border-top-color: var(--white);
    border-radius: 50%;
    box-shadow: 0 0 1.5rem rgb(0 0 0 / 0.35), inset 0 0 1.5rem rgb(0 0 0 / 0.35);
    pointer-events: none;
    animation: appear 400ms backwards, turn 1s linear infinite;
  }

  /* a ring that stands still says that all has stopped */
  @media (prefers-reduced-motion: reduce) {
    .wait {
      animation-duration: 400ms, 1s !important;
      animation-iteration-count: 1, infinite !important;
    }
  }

  @keyframes turn {
    to {
      transform: rotate(1turn);
    }
  }
</style>
