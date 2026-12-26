<script lang="ts">
  import { untrack } from 'svelte';
  import { api } from '../lib/api.ts';
  import { lightOf, type Light } from '../lib/light.ts';

  interface Props {
    titleId: number | null;
    /** The colours of the picture shown, once it shows. */
    light?: Light | null;
    /** Stepped back behind what is read over it. */
    dim?: boolean;
  }

  let { titleId, light = $bindable(null), dim = false }: Props = $props();

  // The picture coming in fades over the one it replaces, which goes once covered.
  let shown = $state.raw<{ src: string }[]>([]);
  let ready = $state.raw<{ src: string } | null>(null);
  $effect.pre(() => {
    const next = titleId === null ? [] : [{ src: api.artworkUrl('backdrop', titleId) }];
    untrack(() => {
      // one still loading gives its place up
      shown = [...shown.slice(0, ready ? shown.indexOf(ready) + 1 : 0), ...next];
    });
  });

  // decoded off the page's thread, its colours are read and its fade starts at no cost to the move in hand
  async function show(img: HTMLImageElement, picture: { src: string }) {
    await img.decode().catch(() => {});
    if (!img.isConnected) return;
    light = lightOf(img);
    ready = picture;
  }
</script>

<div class="backdrop" class:dim aria-hidden="true">
  {#each shown as picture (picture)}
    <img
      src={picture.src}
      alt=""
      crossorigin="anonymous"
      class:in={ready === picture || picture !== shown.at(-1)}
      onload={(e) => void show(e.currentTarget as HTMLImageElement, picture)}
      onerror={() => (shown = [])}
      ontransitionend={() => (shown = shown.slice(shown.indexOf(picture)))}
    />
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

  img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center 22%;
    opacity: 0;
    transition: opacity var(--dur-backdrop) ease-out;
  }

  img.in {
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

  /* upright, the picture is the head of the page, scrolls with it, and the words stand under it */
  @media (max-width: 900px) and (orientation: portrait) {
    .backdrop {
      position: absolute;
    }

    img {
      height: 62vh;
      object-position: center;
    }

    .fall {
      height: 62vh;
      background: linear-gradient(0deg, rgb(var(--ink)) 1%, rgb(var(--ink) / 0.7) 26%, transparent 62%);
    }
  }
</style>
