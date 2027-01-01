<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Lang, TopTab } from '../lib/types.ts';
  import Icon, { type IconName } from './Icon.svelte';

  interface Props {
    lang: Lang;
    /** A playlist of channels is kept. */
    live?: boolean;
    activeTab: TopTab;
    onSelectTab: (tab: TopTab) => void;
  }

  let { lang, live, activeTab, onSelectTab }: Props = $props();

  const TABS: { id: TopTab; labelKey: string; icon: IconName }[] = [
    { id: 'home', labelKey: 'nav.home', icon: 'home' },
    { id: 'live', labelKey: 'nav.live', icon: 'live' },
    { id: 'find', labelKey: 'nav.find', icon: 'search' },
    { id: 'settings', labelKey: 'nav.settings', icon: 'sliders' },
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
  <nav class="pill glass-panel">
    {#each TABS.filter((tab) => live || tab.id !== 'live') as tab (tab.id)}
      <button
        type="button"
        class="tab lit"
        class:active={activeTab === tab.id}
        aria-current={activeTab === tab.id ? 'page' : undefined}
        onclick={() => onSelectTab(tab.id)}
      >
        <Icon name={tab.icon} />
        <span class="name"><span>{translate(lang, tab.labelKey)}</span></span>
      </button>
    {/each}
  </nav>
  {#if tv}<time class="t-tabular">{now.toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' })}</time>{/if}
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

  .pill {
    --icon: 1.75rem;
    display: flex;
    gap: 2px;
    height: var(--pill-height);
    padding: 0.4375rem;
    border-radius: var(--radius-pill);
    pointer-events: auto;
  }

  .tab {
    display: flex;
    align-items: center;
    height: 100%;
    padding: 0 1.375rem;
    border-radius: var(--radius-pill);
    font-size: 1.5625rem;
    font-weight: 500;
    letter-spacing: -0.014em;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  /* only the tab shown spells its name, the others keep it for a screen reader */
  .name {
    display: grid;
    grid-template-columns: 0fr;
    opacity: 0;
    transition: grid-template-columns 0.32s var(--ease-calm), opacity 0.2s;
  }

  .name span {
    min-width: 0;
    overflow: hidden;
  }

  .active {
    background: rgb(255 255 255 / 0.17);
    box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.3), inset 0 0 0 1px rgb(255 255 255 / 0.06);
    color: var(--white);
  }

  .active .name {
    grid-template-columns: 1fr;
    opacity: 1;
  }

  .active .name span {
    padding-left: 0.75rem;
  }

  time {
    position: absolute;
    right: var(--gutter);
    line-height: var(--pill-height);
    font-size: 1.625rem;
    font-weight: 500;
  }

  @media (max-width: 600px) {
    .pill {
      --icon: 2rem;
      position: fixed;
      bottom: var(--bar-bottom);
      height: 5.25rem;
      -webkit-backdrop-filter: var(--glass-blur);
      backdrop-filter: var(--glass-blur);
      /* each frame of a scroll draws what it blurs again, as far as its shadow goes */
      box-shadow: 0 1px 4px rgb(0 0 0 / 0.34), var(--glass-edge);
    }

    .tab {
      padding: 0 1.875rem;
    }
  }
</style>
