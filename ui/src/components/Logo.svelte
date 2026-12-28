<script module lang="ts">
  // titles whose lettering is known to be missing: their name is set at once
  const missing = new Set<number>();
</script>

<script lang="ts">
  import { api } from '../lib/api.ts';
  import { fitDisplay } from '../lib/format.ts';
  import { isDark } from '../lib/light.ts';

  /** `as` what it stands for on its screen; `--logo-w`, `--logo-h` and `--logo-type` size it. */
  let { titleId, name, as = 'h1' }: { titleId: number; name: string; as?: 'h1' | 'span' } = $props();

  let none = $state(false);
  let dark = $state(false);
  // the lettering's own shape once known: a wide one takes less height
  let ratio = $state(0);
  // its value alone: the same title read again keeps the image, which loads no second time
  const id = $derived(titleId);
  $effect.pre(() => {
    none = missing.has(id);
    dark = false;
    ratio = 0;
  });
</script>

<!-- The title's own lettering, in a box screens stand on its foot: whatever its height, nothing under it moves. -->
<svelte:element this={as} class="logo" class:head={as === 'h1'} class:none style:--ratio={ratio || null}>
  {#if none}
    <span class="t-display title" use:fitDisplay={name}>{name}</span>
  {:else}
    {#key titleId}
      <img
        src={api.artworkUrl('logo', titleId)}
        alt={name}
        crossorigin="anonymous"
        class:dark
        onload={async (e) => {
          const img = e.currentTarget as HTMLImageElement;
          ratio = img.naturalWidth / img.naturalHeight;
          await img.decode().catch(() => {});
          if (img.isConnected) dark = isDark(img);
        }}
        onerror={() => {
          missing.add(titleId);
          none = true;
        }}
      />
    {/key}
  {/if}
</svelte:element>

<style>
  .logo {
    margin: 0;
    --w: var(--logo-w, 42rem);
    --h: var(--logo-h, 11rem);
    width: min(var(--w), 100%);
    height: min(var(--h), var(--w) / var(--ratio, 1));
    display: flex;
    align-items: flex-end;
  }

  img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    object-position: left bottom;
    /* its name is for a reader, not a flash of text while it loads */
    color: transparent;
  }

  /* lettering drawn for a light page is turned white */
  .dark {
    filter: brightness(0) invert(1);
  }

  .logo.none {
    height: auto;
  }

  .title {
    width: 100%;
    font-size: var(--logo-type, var(--type-display));
    white-space: nowrap;
  }

  .title:global(.wrapped) {
    font-size: var(--logo-type, 3.75rem);
    line-height: 1.06;
    white-space: normal;
    text-wrap: balance;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    padding-bottom: 0.1em;
  }

  @media (max-width: 600px) {
    .head {
      --w: 26rem;
      --h: 9rem;
      margin-inline: auto;
      justify-content: center;
      text-align: center;
    }

    .head img {
      object-position: center bottom;
    }
  }
</style>
