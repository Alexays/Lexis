<script module lang="ts">
  /**
   * A line of a menu: a heading over a group when `run` is absent, else an item, ticked when `checked`. One that
   * `toggles` answers by its new tick, and is no choice of a list to open on.
   */
  export interface MenuItem {
    label: string;
    checked?: boolean;
    toggles?: boolean;
    run?: () => void;
  }
</script>

<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';

  interface Props {
    label: string;
    items: ReadonlyArray<MenuItem>;
    /** The class of its button, which holds `children`. Without one it opens from what `open` is given. */
    trigger?: string;
    focusKey?: string;
    shown?: boolean;
    children?: Snippet;
  }

  let { label, trigger, items, focusKey, shown = $bindable(false), children }: Props = $props();

  let from: HTMLElement;
  let dialog: HTMLDialogElement;

  // A modal dialog: the page under it is inert, and spatial navigation stays inside it.
  // It hangs from what opened it on the side with the more room, and slides over it where that room is short.
  export function open(opener: HTMLElement) {
    from = opener;
    // where that stands at rest, not grown under the focus
    const grown = from.getBoundingClientRect();
    const dx = (grown.width - from.offsetWidth) / 2;
    const dy = (grown.height - from.offsetHeight) / 2;
    const r = { left: grown.left + dx, top: grown.top + dy, bottom: grown.bottom - dy };
    const up = r.top > window.innerHeight - r.bottom;
    dialog.style.setProperty('--x', `${r.left}px`);
    // where a modal dialog gives the focus back as it closes
    from.focus({ preventScroll: true });
    dialog.inert = false;
    dialog.showModal();
    dialog.style.setProperty('--h', `${dialog.offsetHeight}px`);
    dialog.style.setProperty('--y', up ? `calc(${r.top}px - 1rem - var(--h))` : `calc(${r.bottom}px + 1rem)`);
    shown = true;
    // on the choice in use: the next one is a step away, whatever the length of the list
    (dialog.querySelector<HTMLElement>('[role="menuitemradio"][aria-checked="true"]') ?? dialog.querySelector('button'))?.focus();
  }

  // the time to see a tick change
  const SEEN = 500;
  let closing = 0;

  function pick(item: MenuItem) {
    if (closing) return;
    if (item.toggles) closing = window.setTimeout(() => dialog?.close(), SEEN);
    else dialog.close();
    item.run?.();
  }

  function closed() {
    clearTimeout(closing);
    closing = 0;
    shown = dialog.open;
    // still drawn as it fades
    dialog.inert = !shown;
  }
</script>

{#if children}
  <button
    type="button"
    class={trigger}
    aria-haspopup="dialog"
    aria-expanded={shown}
    aria-label={label}
    data-focus-key={focusKey}
    onclick={(e) => open(e.currentTarget)}
  >
    {@render children()}
  </button>
{/if}

<!-- a press beside the lines is a press outside: a touch screen has no back key -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog
  class="glass-raised"
  bind:this={dialog}
  aria-label={label}
  onclick={(e) => e.target === dialog && dialog.close()}
  onclose={closed}
>
  {#each items as item, i (i)}
    {#if item.run}
      <button
        type="button"
        class="option"
        role={item.toggles ? 'menuitemcheckbox' : 'menuitemradio'}
        aria-checked={item.checked ?? false}
        onclick={() => pick(item)}
      >
        {item.label}
        {#if item.checked}<Icon name="check" />{/if}
      </button>
    {:else}
      <p class="heading t-label">{item.label}</p>
    {/if}
  {/each}
</dialog>

<style>
  /* over the page by itself: closed, it is out of the top layer while it fades */
  dialog {
    --edge: var(--overscan);
    position: fixed;
    z-index: 60;
    inset: clamp(var(--edge), var(--y), calc(100vh - var(--edge) - var(--h))) auto auto clamp(var(--gutter), var(--x), calc(100vw - var(--menu-w, 26.25rem) - var(--gutter)));
    margin: 0;
    width: var(--menu-w, 26.25rem);
    max-width: none;
    max-height: min(44rem, calc(100vh - 2 * var(--edge)));
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 0.75rem;
    border: 0;
    /* the glass over the screen's own dark: words stay legible over a bright picture */
    background: var(--glass), rgb(var(--ink) / 0.66);
    color: var(--text);
    scrollbar-width: none;
    transition: opacity var(--dur-focus) ease-out, display var(--dur-focus) allow-discrete;
  }

  dialog:not([open]) {
    opacity: 0;
    pointer-events: none;
  }

  @starting-style {
    dialog[open] {
      opacity: 0;
    }
  }

  dialog::backdrop {
    background: transparent;
  }

  .heading {
    margin: var(--s16) 1.5rem var(--s8);
    font-size: var(--type-caption);
  }

  .option {
    --icon: 1.625rem;
    --press: 0.98;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s16);
    width: 100%;
    min-height: 4.375rem;
    padding: var(--s8) 1.5rem;
    border-radius: 1.25rem;
    font-size: 1.75rem;
    font-weight: 600;
    line-height: 1.2;
    text-align: left;
    outline: none;
  }

  .option:hover,
  .option:focus-visible {
    background: var(--lit);
    color: var(--on-white);
  }

  @media (max-width: 900px) {
    .option {
      min-height: 4.4rem;
    }
  }

  @media (max-width: 600px) {
    dialog {
      inset: auto 1.25rem max(1.25rem, env(safe-area-inset-bottom));
      width: auto;
      max-height: 70vh;
      animation: rise var(--dur-overlay-out) var(--ease-calm);
    }

    dialog::backdrop {
      background: rgb(0 0 0 / 0.5);
    }

    .option {
      min-height: 5rem;
    }
  }
</style>
