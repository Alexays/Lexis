<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Lang, TopTab } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    activeTab: TopTab;
    onSelectTab: (tab: TopTab) => void;
  }

  let { lang, activeTab, onSelectTab }: Props = $props();

  const TABS: { id: TopTab; labelKey: string; icon: string }[] = [
    { id: 'home', labelKey: 'nav.home', icon: 'M20 14.5A8 8 0 0 1 9.5 4 8 8 0 1 0 20 14.5z' },
    { id: 'movies', labelKey: 'nav.movies', icon: 'M6 4.5h12a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-11a2 2 0 0 1 2-2zM8 4.5v15M16 4.5v15M4 12h16' },
    { id: 'series', labelKey: 'nav.series', icon: 'M5.5 6h13a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM9 20.5h6' },
    { id: 'search', labelKey: 'nav.search', icon: 'M17.5 11a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0zM16 16l4.5 4.5' },
  ];

  // a television shows the hour nowhere else; one wake a minute, and none on any other screen
  const tv = matchMedia('(min-width: 1600px)').matches;
  let now = $state(new Date());
  $effect(() => {
    if (!tv) return;
    const next = setTimeout(() => (now = new Date()), 60_000 - (now.getTime() % 60_000));
    return () => clearTimeout(next);
  });
</script>

<!-- The bar scrolls away with its screen; on a phone the tabs stay at the foot. -->
<header class="bar" data-focus-section="current">
  <nav class="pill glass-panel" aria-label="Main navigation">
    {#each TABS as tab (tab.id)}
      <button
        type="button"
        class="tab lit"
        class:active={activeTab === tab.id}
        aria-current={activeTab === tab.id ? 'page' : undefined}
        onclick={() => onSelectTab(tab.id)}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d={tab.icon} /></svg>
        <span>{translate(lang, tab.labelKey)}</span>
      </button>
    {/each}
  </nav>
  <div class="aside">
    {#if tv}<time class="t-tabular">{now.toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' })}</time>{/if}
    <!-- the panel holds the blur, the button the light: a focus never re-blurs what is behind -->
    <div class="settings glass-panel">
      <button
        type="button"
        class="tab lit"
        class:active={activeTab === 'settings'}
        aria-current={activeTab === 'settings' ? 'page' : undefined}
        aria-label={translate(lang, 'nav.settings')}
        onclick={() => onSelectTab('settings')}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 8h9M19 8h1M4 16h1M11 16h9M18.6 8a2.6 2.6 0 1 1-5.2 0 2.6 2.6 0 0 1 5.2 0zM10.6 16a2.6 2.6 0 1 1-5.2 0 2.6 2.6 0 0 1 5.2 0z" /></svg>
      </button>
    </div>
  </div>
</header>

<style>
  .bar {
    position: absolute;
    top: var(--pill-top);
    left: 0;
    right: 0;
    z-index: 40;
    display: flex;
    justify-content: center;
    pointer-events: none;
  }

  .pill,
  .settings {
    display: flex;
    align-items: center;
    gap: 2px;
    height: var(--pill-height);
    padding: 0.4375rem;
    border-radius: var(--radius-pill);
    pointer-events: auto;
  }

  .aside {
    position: absolute;
    top: 0;
    right: var(--gutter);
    height: var(--pill-height);
    display: flex;
    align-items: center;
    gap: 1.75rem;
  }

  .tab {
    display: grid;
    place-items: center;
    height: 100%;
    padding: 0 1.6875rem;
    border-radius: var(--radius-pill);
    font-size: 1.5625rem;
    font-weight: 500;
    letter-spacing: -0.014em;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .settings .tab {
    width: calc(var(--pill-height) - 2 * 0.4375rem);
    padding: 0;
  }

  .active {
    background: rgb(255 255 255 / 0.17);
    box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.3), inset 0 0 0 1px rgb(255 255 255 / 0.06);
    color: var(--white);
  }

  .pill svg {
    display: none;
  }

  svg {
    width: 1.75rem;
    height: 1.75rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  time {
    font-size: 1.625rem;
    font-weight: 500;
  }

  @media (max-width: 600px) {
    .pill {
      position: fixed;
      bottom: max(1.25rem, env(safe-area-inset-bottom));
      height: 6.25rem;
      width: calc(100% - 2.5rem);
      padding: 0.5rem;
    }

    .pill .tab {
      flex: 1;
      min-width: 0;
      padding: 0;
      align-content: center;
      gap: 0.375rem;
      font-size: 1rem;
    }

    .pill svg {
      display: block;
      width: 2.25rem;
      height: 2.25rem;
    }
  }
</style>
