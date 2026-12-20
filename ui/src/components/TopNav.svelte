<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Lang, TopTab } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    activeTab: TopTab;
    onSelectTab: (tab: TopTab) => void;
  }

  let { lang, activeTab, onSelectTab }: Props = $props();

  const TABS: { id: TopTab; labelKey: string; round?: boolean }[] = [
    { id: 'search', labelKey: 'nav.search', round: true },
    { id: 'home', labelKey: 'nav.home' },
    { id: 'movies', labelKey: 'nav.movies' },
    { id: 'series', labelKey: 'nav.series' },
    { id: 'watchlist', labelKey: 'nav.watchlist' },
    { id: 'settings', labelKey: 'nav.settings', round: true },
  ];
</script>

<!-- The bar scrolls away with its screen, as the tvOS one does. -->
<header class="bar">
  <nav class="pill" aria-label="Main navigation" data-focus-section="current">
    {#each TABS as tab (tab.id)}
      <button
        type="button"
        class="tab"
        class:round={tab.round}
        class:active={activeTab === tab.id}
        aria-current={activeTab === tab.id ? 'page' : undefined}
        aria-label={tab.round ? translate(lang, tab.labelKey) : undefined}
        onclick={() => onSelectTab(tab.id)}
      >
        {#if tab.id === 'search'}
          <svg viewBox="0 0 26 26" aria-hidden="true"
            ><circle cx="11" cy="11" r="8" /><path d="M17 17l7 7" /></svg
          >
        {:else if tab.id === 'settings'}
          <svg viewBox="0 0 26 26" aria-hidden="true"
            ><path d="M2 6h22M2 13h22M2 20h22" /><circle cx="16" cy="6" r="2.6" /><circle
              cx="8"
              cy="13"
              r="2.6"
            /><circle cx="15" cy="20" r="2.6" /></svg
          >
        {:else}
          {translate(lang, tab.labelKey)}
        {/if}
      </button>
    {/each}
  </nav>
</header>

<style>
  .bar {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    z-index: 40;
    display: flex;
    justify-content: center;
    padding-top: var(--pill-top);
    pointer-events: none;
  }

  .pill {
    display: flex;
    align-items: center;
    gap: var(--s8);
    height: var(--pill-height);
    padding: var(--s8);
    border-radius: var(--radius-pill);
    background: var(--glass-raised);
    backdrop-filter: blur(30px) saturate(160%);
    -webkit-backdrop-filter: blur(30px) saturate(160%);
    box-shadow: inset 0 0 0 1px rgba(244, 241, 250, 0.1);
    pointer-events: auto;
  }

  .tab {
    height: calc(var(--pill-height) - 2 * var(--s8));
    padding: 0 var(--pill-padding);
    border-radius: var(--radius-pill);
    font-size: var(--type-body);
    font-weight: 500;
    color: var(--text-secondary);
    transition:
      transform var(--dur-focus) ease-out,
      background-color var(--dur-focus) ease-out,
      box-shadow var(--dur-focus) ease-out,
      color var(--dur-focus) ease-out;
  }

  .tab.round {
    width: calc(var(--pill-height) - 2 * var(--s8));
    padding: 0;
    display: grid;
    place-items: center;
  }

  .tab svg {
    width: 26px;
    height: 26px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2.4;
    stroke-linecap: round;
  }

  .tab.active {
    background: rgba(244, 241, 250, 0.2);
    color: var(--white);
  }

  .tab:hover,
  .tab:focus-visible {
    outline: none;
    background: var(--white);
    color: var(--on-white);
    box-shadow: 0 12px 26px rgba(0, 0, 0, 0.4);
    transform: scale(var(--focus-tab));
  }
</style>
