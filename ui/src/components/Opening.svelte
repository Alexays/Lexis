<script lang="ts">
  import type { Snippet } from 'svelte';
  import { translate } from '../lib/i18n.ts';
  import type { Lang } from '../lib/types.ts';
  import Ring from './Ring.svelte';

  interface Props {
    lang: Lang;
    /** It lasts, and has the screen. */
    shown: boolean;
    /** The round Back, for a finger or a pointer. */
    back: Snippet<[() => void]>;
    onGiveUp: () => void;
  }

  let { lang, shown = $bindable(), back, onGiveUp }: Props = $props();

  let dialog: HTMLDialogElement;

  $effect(() => {
    const late = setTimeout(() => {
      shown = true;
      dialog.showModal();
      // the remote on it and not on its Back, which a press would then mean
      dialog.focus();
    }, 300);
    return () => clearTimeout(late);
  });

  /** Gives the focus back, which a dialog only removed does not. */
  export function close() {
    dialog.close();
  }

  // Its keys are heard before the page and the player under it: Back alone does something.
  function onKeyDown(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === 'Escape' || e.key === 'Backspace') onGiveUp();
    else if (!e.repeat) return;
    e.preventDefault();
  }
</script>

<svelte:window onkeydowncapture={onKeyDown} />

<!-- a film being opened, over the page or the player it was asked from -->
<dialog bind:this={dialog} tabindex="-1" aria-label={translate(lang, 'common.loading')} oncancel={onGiveUp}>
  {#if shown}<Ring {lang} after={0} />{/if}
  {@render back(onGiveUp)}
</dialog>

<style>
  dialog {
    width: 100vw;
    max-width: none;
    height: 100vh;
    max-height: none;
    margin: 0;
    padding: 0;
    border: 0;
    background: #000;
    animation: appear var(--dur-overlay-out) ease-out;
  }
</style>
