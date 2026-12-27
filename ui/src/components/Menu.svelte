<script module lang="ts">
  /** A line of a menu: a heading over a group when `run` is absent, else an item, ticked when `checked`. */
  export interface MenuItem {
    label: string;
    checked?: boolean;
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
  let ticks = $derived(items.some((i) => i.checked !== undefined));

  let from: HTMLElement;
  let dialog: HTMLDialogElement;

  // A modal dialog: the page under it is inert, and spatial navigation stays inside it.
  // It hangs from what opened it on the side with the more room, and scrolls past that room.
  export function open(opener: HTMLElement) {
    from = opener;
    // where that stands at rest, not grown under the focus
    const grown = from.getBoundingClientRect();
    const dx = (grown.width - from.offsetWidth) / 2;
    const dy = (grown.height - from.offsetHeight) / 2;
    const r = { left: grown.left + dx, top: grown.top + dy, bottom: grown.bottom - dy };
    const up = r.top > window.innerHeight - r.bottom;
    dialog.classList.toggle('up', up);
    dialog.style.setProperty('--x', `${r.left}px`);
    dialog.style.setProperty('--y', `${up ? window.innerHeight - r.top : r.bottom}px`);
    dialog.showModal();
    shown = true;
    // on the choice in use: the next one is a step away, whatever the length of the list
    (dialog.querySelector<HTMLElement>('[aria-checked="true"]') ?? dialog.querySelector('button'))?.focus();
  }

  function pick(item: MenuItem) {
    dialog.close();
    item.run?.();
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
  class="glass-panel"
  bind:this={dialog}
  aria-label={label}
  onclick={(e) => e.target === dialog && dialog.close()}
  onclose={() => {
    // a line that opens another list opened it here
    if (dialog.open) return;
    shown = false;
    from.focus({ preventScroll: true });
  }}
>
  {#each items as item, i (i)}
    {#if item.run}
      <button
        type="button"
        class="option"
        role="menuitemcheckbox"
        aria-checked={item.checked ?? false}
        onclick={() => pick(item)}
      >
        {#if ticks}<span class="tick"><Icon name="check" /></span>{/if}
        {item.label}
      </button>
    {:else}
      <p class="heading t-label">{item.label}</p>
    {/if}
  {/each}
</dialog>

<style>
  dialog {
    --edge: var(--overscan);
    --from: calc(var(--y) + 1rem);
    position: fixed;
    inset: var(--from) auto auto clamp(var(--gutter), var(--x), calc(100vw - var(--menu-w, 26.25rem) - var(--gutter)));
    margin: 0;
    width: var(--menu-w, 26.25rem);
    max-width: none;
    max-height: min(44rem, calc(100vh - var(--from) - var(--edge)));
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 0.75rem;
    border: 0;
    /* the glass over the screen's own dark: words stay legible over a bright picture */
    background: var(--glass), rgb(var(--ink) / 0.66);
    color: var(--text);
    scrollbar-width: none;
    animation: appear var(--dur-focus) ease-out;
  }

  dialog:global(.up) {
    top: auto;
    bottom: var(--from);
  }

  @keyframes appear {
    from {
      opacity: 0;
      translate: 0 var(--rise, 0);
    }
  }

  dialog::backdrop {
    background: transparent;
  }

  .heading {
    margin: var(--s16) 1.5rem var(--s8);
  }

  .option {
    display: flex;
    align-items: center;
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

  .tick {
    --icon: 1.625rem;
    display: grid;
    visibility: hidden;
  }

  .option[aria-checked='true'] .tick {
    visibility: visible;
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
    dialog,
    dialog:global(.up) {
      --rise: 2rem;
      inset: auto 1.25rem max(1.25rem, env(safe-area-inset-bottom));
      width: auto;
      max-height: 70vh;
      animation-duration: var(--dur-overlay-out);
      animation-timing-function: var(--ease-calm);
    }

    dialog::backdrop {
      background: rgb(0 0 0 / 0.5);
    }

    .option {
      min-height: 5rem;
    }
  }
</style>
