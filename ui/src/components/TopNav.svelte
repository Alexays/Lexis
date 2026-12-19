<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Lang, TopTab } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    activeTab: TopTab;
    canBack: boolean;
    scanning: boolean;
    onSelectTab: (tab: TopTab) => void;
    onBack: () => void;
  }

  let { lang, activeTab, canBack, scanning, onSelectTab, onBack }: Props = $props();

  const TABS: { id: TopTab; labelKey: string }[] = [
    { id: 'home', labelKey: 'nav.home' },
    { id: 'tonight', labelKey: 'nav.tonight' },
    { id: 'library', labelKey: 'nav.library' },
    { id: 'search', labelKey: 'nav.search' },
    { id: 'taste', labelKey: 'nav.taste' },
    { id: 'stats', labelKey: 'nav.stats' },
    { id: 'settings', labelKey: 'nav.settings' },
  ];
</script>

<header class="nav-shell">
  <div class="nav-left">
    {#if canBack}
      <button
        type="button"
        class="back-pill"
        onclick={onBack}
        aria-label={translate(lang, 'common.back')}
      >
        <span class="back-arrow" aria-hidden="true">‹</span>
        <span>{translate(lang, 'common.back')}</span>
      </button>
    {/if}
  </div>

  <nav class="nav-pill" aria-label="Main navigation">
    {#each TABS as tab (tab.id)}
      <button
        type="button"
        class="nav-item"
        class:active={activeTab === tab.id && !canBack}
        aria-current={activeTab === tab.id && !canBack ? 'page' : undefined}
        onclick={() => onSelectTab(tab.id)}
      >
        {translate(lang, tab.labelKey)}
      </button>
    {/each}
  </nav>

  <div class="nav-right">
    {#if scanning}
      <span class="scan-pill" role="status">
        <span class="scan-dot"></span>
        {translate(lang, 'settings.scanning')}
      </span>
    {/if}
  </div>
</header>

<style>
  .nav-shell {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    z-index: 40;
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    padding: 14px var(--gutter) 12px;
    padding-left: max(var(--gutter), 88px);
    background: linear-gradient(
      to bottom,
      rgba(11, 11, 15, 0.92) 0%,
      rgba(11, 11, 15, 0.62) 68%,
      rgba(11, 11, 15, 0) 100%
    );
    pointer-events: none;
  }

  .nav-left,
  .nav-right {
    display: flex;
    align-items: center;
    pointer-events: auto;
  }

  .nav-right {
    justify-content: flex-end;
  }

  .nav-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 5px;
    border-radius: var(--radius-pill);
    background: var(--glass-panel);
    border: 1px solid var(--glass-rule);
    backdrop-filter: blur(26px) saturate(150%);
    -webkit-backdrop-filter: blur(26px) saturate(150%);
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.36);
    pointer-events: auto;
  }

  .nav-item {
    padding: 8px 16px;
    border-radius: var(--radius-pill);
    font-size: 13.5px;
    font-weight: 600;
    letter-spacing: -0.005em;
    color: var(--text-secondary);
    transition:
      transform var(--dur-pill) var(--ease-calm),
      background-color var(--dur-pill) var(--ease-calm),
      color var(--dur-pill) var(--ease-calm);
    will-change: transform;
  }

  .nav-item.active {
    background: var(--glass-accented);
    color: var(--white);
  }

  .nav-item:hover,
  .nav-item:focus-visible {
    outline: none;
    background: var(--white);
    color: var(--on-white);
    transform: scale(1.04);
  }

  .back-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 8px 15px 8px 11px;
    border-radius: var(--radius-pill);
    background: var(--glass-control);
    border: 1px solid var(--glass-rule);
    color: var(--text);
    font-size: 13.5px;
    font-weight: 600;
    backdrop-filter: blur(20px);
    -webkit-backdrop-filter: blur(20px);
    transition:
      transform var(--dur-focus) var(--ease-calm),
      background-color var(--dur-focus) var(--ease-calm),
      color var(--dur-focus) var(--ease-calm);
  }

  .back-pill:hover,
  .back-pill:focus-visible {
    outline: none;
    background: var(--white);
    color: var(--on-white);
    transform: scale(var(--focus-wide));
  }

  .back-arrow {
    font-size: 18px;
    line-height: 1;
    margin-top: -1px;
  }

  .scan-pill {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 7px 13px;
    border-radius: var(--radius-pill);
    background: var(--glass-panel);
    border: 1px solid var(--glass-rule);
    color: var(--text-secondary);
    font-size: 12px;
    font-weight: 500;
  }

  .scan-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 8px var(--accent);
  }

  @media (max-width: 900px) {
    .nav-shell {
      grid-template-columns: auto 1fr;
      padding-left: 78px;
    }
    .nav-right {
      display: none;
    }
    .nav-item {
      padding: 7px 11px;
      font-size: 12.5px;
    }
  }
</style>
