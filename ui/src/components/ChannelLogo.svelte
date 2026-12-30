<script module lang="ts">
  import { SvelteMap } from 'svelte/reactivity';
  import { api } from '../lib/api.ts';
  import { tintOf, type Tint } from '../lib/tint.ts';
  import type { Channel } from '../lib/types.ts';

  /** What each logo read lends its channel. */
  export const tints = new SvelteMap<string, Tint>();
  // when those that did not come were asked for: one drawn again later asks again
  const missed = new SvelteMap<string, number>();
  const AGAIN = 60_000;
</script>

<script lang="ts">
  /** A round one as wide as `--disc`, or `bare`, as large as what holds it. */
  let { channel, bare = false }: { channel: Channel; bare?: boolean } = $props();

  let tint = $derived(tints.get(channel.id));
</script>

<span class={bare ? 'bare' : 'disc'} style:--own={tint?.ground ?? tint?.own} aria-hidden="true">
  {#if channel.logo && Date.now() - (missed.get(channel.id) ?? 0) > AGAIN}
    {#key channel.id}
      <img
        class:dark={tint?.dark}
        class:plate={tint?.ground !== tint?.own && tint?.ground}
        src={api.artworkUrl('channel', channel.id)}
        alt=""
        crossorigin="anonymous"
        decoding="async"
        onload={(e) => {
          const img = e.currentTarget as HTMLImageElement;
          // one that comes once its channel has given its place up is not the next one's
          const read = img.isConnected && !tint && tintOf(img);
          if (read) tints.set(channel.id, read);
        }}
        onerror={(e) => (e.currentTarget as Element).isConnected && missed.set(channel.id, Date.now())}
      />
    {/key}
  {:else}
    {(channel.name.match(/[\p{L}\p{N}]+/gu) ?? []).slice(0, 2).map((w) => [...w][0]).join('').toUpperCase()}
  {/if}
</span>

<style>
  span {
    flex: none;
    display: grid;
    /* a row of its own height would be as tall as a square logo */
    grid-template: 100% / 100%;
    place-items: center;
    font-family: var(--font-display);
    font-weight: 800;
    letter-spacing: -0.03em;
    color: var(--white);
  }

  .disc {
    width: var(--disc);
    height: var(--disc);
    padding: calc(var(--disc) * 0.14);
    border-radius: 50%;
    overflow: hidden;
    background: rgb(var(--own, 58 61 70));
    box-shadow: 0 0 0 calc(var(--disc) * 0.05) var(--white), 0 0.45rem 1.2rem rgb(0 0 0 / 0.5);
    font-size: calc(var(--disc) * 0.33);
  }

  .bare {
    width: 100%;
    height: 100%;
    font-size: 3.9rem;
  }

  img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  /* one on a ground of its own is a plate on another colour */
  .bare .plate {
    width: auto;
    border-radius: 0.5rem;
  }

  /* lettering drawn for a light page is turned white */
  .dark {
    filter: brightness(0) invert(1);
  }
</style>
