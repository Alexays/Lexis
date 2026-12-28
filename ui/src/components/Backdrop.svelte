<script lang="ts">
  import { untrack } from 'svelte';
  import { api } from '../lib/api.ts';
  import type { Behind } from '../lib/behind.svelte.ts';
  import { lightOf, type Light } from '../lib/light.ts';

  /** `light` is the colours of the picture shown, once it shows. */
  let { behind, light = $bindable(null) }: { behind: Behind; light?: Light | null } = $props();

  // The picture coming in fades over the one it replaces, which goes once covered. The one there stays for another
  // screen of its title, and unseen behind a screen without any.
  let shown = $state.raw<{ src: string }[]>([]);
  let ready = $state.raw<{ src: string } | null>(null);
  $effect.pre(() => {
    const src = behind.titleId === null ? null : api.artworkUrl('backdrop', behind.titleId);
    untrack(() => {
      if (!src || src === shown.at(-1)?.src) return;
      // one still loading gives its place up
      shown = [...shown.slice(0, ready ? shown.indexOf(ready) + 1 : 0), { src }];
    });
  });

  // decoded off the page's thread, its colours are read and its fade starts at no cost to the move in hand
  async function show(img: HTMLImageElement, picture: { src: string }) {
    await img.decode().catch(() => {});
    if (!img.isConnected) return;
    light = lightOf(img, img.nextElementSibling as HTMLCanvasElement);
    ready = picture;
  }
</script>

<div class="backdrop" class:dim={behind.dim} class:soft={behind.soft} hidden={behind.titleId === null} aria-hidden="true">
  {#each shown as picture (picture)}
    <div class="picture" class:in={ready === picture || picture !== shown.at(-1)} ontransitionend={(e) => e.target === e.currentTarget && (shown = shown.slice(shown.indexOf(picture)))}>
      <img src={picture.src} alt="" crossorigin="anonymous" onload={(e) => void show(e.currentTarget as HTMLImageElement, picture)} onerror={() => (shown = [])} />
      <canvas width="96" height="54"></canvas>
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

  .picture.in,
  .soft canvas {
    opacity: 1;
  }

  /* as large as the screen, and drawn only where it shows */
  canvas {
    visibility: hidden;
    transition: opacity var(--dur-backdrop) ease-out, visibility var(--dur-backdrop);
  }

  .soft canvas {
    visibility: visible;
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
