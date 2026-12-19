<script lang="ts" generics="T">
  interface Props {
    label: string;
    selected?: boolean;
    options: ReadonlyArray<{ value: T; label: string }>;
    current: T;
    onPick: (value: T) => void;
  }

  let { label, selected = false, options, current, onPick }: Props = $props();

  let button: HTMLButtonElement;
  let dialog: HTMLDialogElement;

  // A modal dialog: the page under it is inert, and spatial navigation stays inside it.
  function open() {
    const r = button.getBoundingClientRect();
    dialog.style.left = `${r.left}px`;
    dialog.style.top = `${r.bottom + 16}px`;
    dialog.showModal();
    dialog.querySelector<HTMLElement>('[aria-checked="true"]')?.focus();
  }

  function pick(value: T) {
    dialog.close();
    if (value !== current) onPick(value);
  }
</script>

<button type="button" class="chip pill" class:active={selected} bind:this={button} onclick={open}>
  {label}
  <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 6l5 5 5-5" /></svg>
</button>

<dialog bind:this={dialog} aria-label={label} onclose={() => button.focus({ preventScroll: true })}>
  {#each options as option (option.value)}
    <button
      type="button"
      class="option"
      role="menuitemradio"
      aria-checked={option.value === current}
      onclick={() => pick(option.value)}
    >
      <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5l3.2 3.2L13 4.5" /></svg>
      {option.label}
    </button>
  {/each}
</dialog>

<style>
  .pill svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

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
