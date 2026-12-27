<script module lang="ts">
  import type { IconName } from './Icon.svelte';

  export interface PlayerSetting {
    icon: IconName;
    label: string;
    /** Its value in words, and what gives the one `by` places further; none for an action. */
    value?: string;
    step?: (by: 1 | -1, wraps: boolean) => void;
    run?: () => void;
  }

  /** The value `by` places after `now` in `all`: a press goes round, an arrow stops at the ends. */
  export function stepped<T>(all: readonly T[], now: T, by: number, wraps: boolean): T {
    const at = all.indexOf(now) + by;
    return all[wraps ? (at + all.length) % all.length : Math.max(0, Math.min(all.length - 1, at))];
  }
</script>

<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';

  let { label, settings, figures }: { label: string; settings: PlayerSetting[]; figures?: Snippet } = $props();

  let panel: HTMLDivElement;
  $effect(() => panel.querySelector('button')?.focus());

  // left and right are the value's: the arrows that move the focus never see them
  function turn(e: KeyboardEvent, setting: PlayerSetting) {
    if (!setting.step || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return;
    e.preventDefault();
    e.stopPropagation();
    setting.step(e.key === 'ArrowLeft' ? -1 : 1, false);
  }
</script>

<div class="settings glass-panel" role="dialog" aria-label={label} bind:this={panel}>
  {#each settings as s (s.label)}
    <button type="button" class="row lit" onkeydown={(e) => turn(e, s)} onclick={() => (s.run ? s.run() : s.step?.(1, true))}>
      <Icon name={s.icon} />
      <span class="name">{s.label}</span>
      {#if s.value}<span class="value t-tabular"><Icon name="back" />{s.value}<Icon name="next" /></span>{/if}
    </button>
  {/each}
  {@render figures?.()}
</div>

<style>
  /* where the controls it comes from were */
  .settings {
    position: absolute;
    right: var(--gutter);
    bottom: var(--overscan);
    width: min(52rem, 100% - 2 * var(--gutter));
    max-height: calc(100% - 12rem);
    overflow: hidden auto;
    scrollbar-width: none;
    padding: 1rem;
    border-radius: 2.5rem;
    animation: settings-in 350ms var(--ease-calm);
  }

  @keyframes settings-in {
    from {
      opacity: 0;
      transform: translateY(1.5rem);
    }
  }

  .row {
    --icon: 2rem;
    /* a full row turns white where it stands */
    --focus-wide: 1;
    width: 100%;
    display: flex;
    align-items: center;
    gap: 1.375rem;
    min-height: 4.75rem;
    padding: 0.75rem 1.5rem;
    border-radius: 1.5rem;
    font-size: 1.75rem;
    font-weight: 600;
    text-align: left;
    color: var(--text);
  }

  .name {
    flex: 1;
  }

  .value {
    --icon: 1.375rem;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-weight: 500;
    opacity: 0.75;
  }

  /* what left and right turn shows on the row they turn */
  .row:not(:focus-visible) .value :global(svg) {
    visibility: hidden;
  }

  @media (max-width: 600px) {
    .settings {
      position: fixed;
      z-index: 4;
      left: 1.2rem;
      right: 1.2rem;
      bottom: calc(1.2rem + env(safe-area-inset-bottom));
      width: auto;
      max-height: 70%;
    }
  }

  @media (max-height: 500px) {
    .settings {
      bottom: 1.6rem;
      max-height: calc(100% - 3.2rem);
    }
  }
</style>
