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

  interface Props {
    label: string;
    trigger: string;
    items: ReadonlyArray<MenuItem>;
    focusKey?: string;
    children: Snippet;
  }

  let { label, trigger, items, focusKey, children }: Props = $props();

  let button: HTMLButtonElement;
  let dialog: HTMLDialogElement;

  // A modal dialog: the page under it is inert, and spatial navigation stays inside it.
  // It hangs from its button on the side with the more room, and scrolls past that room.
  function open() {
    const r = button.getBoundingClientRect();
    const up = r.top > window.innerHeight - r.bottom;
    dialog.classList.toggle('up', up);
    dialog.style.setProperty('--x', `${r.left}px`);
    dialog.style.setProperty('--y', `${up ? window.innerHeight - r.top : r.bottom}px`);
    dialog.showModal();
    // on its first line, as the system menu opens; the choice in use only ticked
    dialog.querySelector('button')?.focus();
  }

  function pick(item: MenuItem) {
    dialog.close();
    item.run?.();
  }
</script>

<button
  type="button"
  class={trigger}
  aria-haspopup="dialog"
  aria-label={label}
  data-focus-key={focusKey}
  bind:this={button}
  onclick={open}
>
  {@render children()}
</button>

<!-- a press beside the lines is a press outside: a touch screen has no back key -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog
  class="glass-panel"
  bind:this={dialog}
  aria-label={label}
  onclick={(e) => e.target === dialog && dialog.close()}
  onclose={() => button.focus({ preventScroll: true })}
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
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5l3.2 3.2L13 4.5" /></svg>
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
    --from: calc(var(--y) + 0.75rem);
    position: fixed;
    inset: var(--from) auto auto clamp(var(--edge), var(--x), calc(100vw - 28.125rem - var(--edge)));
    margin: 0;
    width: 28.125rem;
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
    margin: var(--s16) 1.25rem var(--s8);
  }

  .option {
    display: flex;
    align-items: center;
    gap: var(--s16);
    width: 100%;
    min-height: 4.125rem;
    padding: var(--s8) 1.25rem;
    border-radius: 1.25rem;
    font-size: var(--type-caption);
    font-weight: 500;
    text-align: left;
    outline: none;
  }

  .option svg {
    flex: none;
    width: 1.5rem;
    height: 1.5rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2.2;
    stroke-linecap: round;
    stroke-linejoin: round;
    visibility: hidden;
  }

  .option[aria-checked='true'] svg {
    visibility: visible;
  }

  .option:hover,
  .option:focus-visible {
    background: var(--lit);
    color: var(--on-white);
  }

  @media (max-width: 900px) {
    dialog {
      --edge: var(--gutter);
    }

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
