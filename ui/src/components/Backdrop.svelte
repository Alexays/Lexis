<script lang="ts">
  import { untrack } from 'svelte';
  import { api } from '../lib/api.ts';
  import type { Behind } from '../lib/behind.svelte.ts';
  import { lightOf, type Light } from '../lib/light.ts';

  /** `light` is the colours of the picture shown, once it shows. */
  let { behind, light = $bindable(null) }: { behind: Behind; light?: Light | null } = $props();

  // Each fades in over the one it replaces, which goes once covered. The one there stays for another screen of its
  // title; without a title, or for one that has none, they all go as one with their shade, over what is behind them.
  let shown = $state.raw<{ src: string }[]>([]);
  let next = $state.raw<{ src: string } | null>(null);
  // the last one is still wanted
  let on = $state(false);
  // the screen that asked for it: its picture goes as it was shown there
  let asker = $state.raw(untrack(() => behind));
  $effect.pre(() => {
    if (behind.titleId !== null) asker = behind;
    const src = behind.titleId === null ? null : api.artworkUrl('backdrop', behind.titleId);
    untrack(() => {
      if (!src) clear();
      else if (on && src === shown.at(-1)?.src) next = null;
      else if (src !== next?.src) next = { src };
    });
  });

  function clear() {
    next = light = null;
    on = false;
  }

  // decoded off the page's thread, its colours are read and its fade starts at no cost to the move in hand
  async function show(img: HTMLImageElement, picture: { src: string }) {
    await img.decode().catch(() => {});
    if (picture !== next) return;
    light = lightOf(img, img.nextElementSibling as HTMLCanvasElement);
    shown = [...shown, picture];
    next = null;
    on = true;
  }
</script>

<div
  class="backdrop"
  class:on
  class:dim={asker.dim}
  class:soft={asker.soft}
  hidden={!shown.length && !next}
  aria-hidden="true"
  ontransitionend={(e) => e.target === e.currentTarget && !on && (shown = [])}
>
  {#each next ? [...shown, next] : shown as picture (picture)}
    <div class="picture" class:in={picture !== next} ontransitionend={(e) => e.target === e.currentTarget && (shown = shown.slice(shown.indexOf(picture)))}>
      <img
        src={picture.src}
        alt=""
        crossorigin="anonymous"
        onload={(e) => void show(e.currentTarget as HTMLImageElement, picture)}
        onerror={() => picture === next && clear()}
      />
      <canvas></canvas>
    </div>
  {/each}
  <div class="fall"></div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: -1;
    overflow: hidden;
    background: rgb(var(--ink));
    opacity: 0;
    transition: opacity var(--dur-backdrop) ease-out;
  }

  .backdrop.on {
    opacity: 1;
  }

  .picture,
  img,
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }

  img {
    object-fit: cover;
    object-position: center 22%;
  }

  .picture,
  .fall {
    will-change: opacity;
  }

  .picture,
  canvas {
    opacity: 0;
    transition: opacity var(--dur-backdrop) ease-out;
  }

  /* the first comes with what holds it */
  .picture.in,
  .picture:first-child,
  .soft canvas {
    opacity: 1;
  }

  /* the picture sinks into its own dark, under the words and at the foot */
  .fall {
    position: absolute;
    inset: 0;
    background:
      linear-gradient(180deg, rgb(var(--ink) / 0.5), transparent 18%),
      linear-gradient(90deg, rgb(var(--ink) / 0.84), rgb(var(--ink) / 0.58) 36%, transparent 68%),
      linear-gradient(0deg, rgb(var(--ink)) 3%, rgb(var(--ink) / 0.86) 24%, rgb(var(--ink) / 0.2) 52%, transparent 70%);
  }

  .fall::after {
    content: '';
    position: absolute;
    inset: 0;
    background: rgb(var(--ink) / 0.72);
    opacity: 0;
    transition: opacity var(--dur-backdrop) ease-out;
  }

  .dim .fall::after {
    opacity: 1;
  }

  .soft .fall::after {
    opacity: 0.55;
  }

  /* upright, the picture is the head of the page, scrolls with it, and the words stand under it */
  @media (max-width: 900px) and (orientation: portrait) {
    .backdrop {
      position: absolute;
    }

    .picture {
      height: 62vh;
    }

    img {
      object-position: center;
    }

    .fall {
      height: 62vh;
      background: linear-gradient(0deg, rgb(var(--ink)) 1%, rgb(var(--ink) / 0.7) 26%, transparent 62%);
    }
  }
</style>
