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
  function open() {
    const r = button.getBoundingClientRect();
    dialog.style.left = `${r.left}px`;
    dialog.style.top = `${r.bottom + 16}px`;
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

<dialog bind:this={dialog} aria-label={label} onclose={() => button.focus({ preventScroll: true })}>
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
    position: fixed;
    margin: 0;
    width: 450px;
    max-height: 640px;
    overflow-y: auto;
    padding: var(--s16);
    border-radius: 40px;
    border: 1px solid var(--glass-rule);
    background: var(--bg-2);
    color: var(--text);
    box-shadow: var(--shadow-focus);
    scrollbar-width: none;
  }

  dialog::backdrop {
    background: transparent;
  }

  .heading {
    margin: var(--s16) var(--s24) var(--s8);
  }

  .option {
    display: flex;
    align-items: center;
    gap: var(--s16);
    width: 100%;
    height: 66px;
    padding: 0 var(--s24);
    border-radius: var(--radius-pill);
    font-size: var(--type-caption);
    font-weight: 500;
    text-align: left;
    outline: none;
  }

  .option svg {
    flex: none;
    width: 24px;
    height: 24px;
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
    background: var(--white);
    color: var(--on-white);
  }
</style>
