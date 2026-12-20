<script lang="ts">
  import { api } from '../lib/api.ts';
  import { screenRead } from '../lib/focus.ts';
  import { formatDuration } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang, RecoStats } from '../lib/types.ts';

  interface Props {
    lang: Lang;
  }

  let { lang }: Props = $props();

  let days = $state<number>(30);
  let stats = $state<RecoStats | null>(null);
  let loading = $state(true);

  async function loadStats(windowDays: number) {
    loading = true;
    try {
      stats = await api.stats(windowDays);
    } catch {
      stats = null;
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void loadStats(days);
  });

  let finishRate = $derived(
    stats && stats.launches > 0 ? Math.round((stats.finished / stats.launches) * 100) : 0,
  );
  let trioRate = $derived(
    stats && stats.trio_evenings > 0
      ? Math.round((stats.trio_accepted / stats.trio_evenings) * 100)
      : 0,
  );
</script>

<div class="stats-screen" use:screenRead={loading}>
  <header class="head">
    <div>
      <span class="t-label">{translate(lang, 'stats.head')}</span>
      <h1 class="t-title">{translate(lang, 'stats.title')}</h1>
    </div>

    <div class="window-tabs">
      {#each [7, 30, 90] as d (d)}
        <button
          type="button"
          class="chip t-tabular"
          class:active={days === d}
          onclick={() => (days = d)}
        >
          {translate(lang, 'stats.days', { n: d })}
        </button>
      {/each}
    </div>
  </header>

  {#if loading}
    <p class="t-label">{translate(lang, 'common.loading')}</p>
  {:else if !stats || (stats.launches === 0 && stats.trio_evenings === 0)}
    <div class="empty glass-panel">
      <p>{translate(lang, 'stats.noData')}</p>
    </div>
  {:else}
    <div class="kpi-grid">
      <div class="kpi glass-panel">
        <span class="t-label">{translate(lang, 'stats.launches')}</span>
        <strong class="kpi-val t-tabular">{stats.launches}</strong>
      </div>

      <div class="kpi glass-panel">
        <span class="t-label">{translate(lang, 'stats.finished')}</span>
        <strong class="kpi-val t-tabular">
          {stats.finished}
          <span class="kpi-sub">({finishRate}%)</span>
        </strong>
      </div>

      <div class="kpi glass-panel">
        <span class="t-label">{translate(lang, 'stats.trio')}</span>
        <strong class="kpi-val t-tabular">
          {stats.trio_accepted}/{stats.trio_evenings}
          {#if stats.trio_evenings > 0}
            <span class="kpi-sub">({trioRate}%)</span>
          {/if}
        </strong>
      </div>

      <div class="kpi glass-panel">
        <span class="t-label">{translate(lang, 'stats.decision')}</span>
        <strong class="kpi-val t-tabular">
          {stats.median_decision_secs != null
            ? formatDuration(stats.median_decision_secs, lang)
            : '-'}
        </strong>
      </div>

      <div class="kpi glass-panel">
        <span class="t-label">{translate(lang, 'stats.deferrals')}</span>
        <strong class="kpi-val t-tabular">{stats.deferrals_per_evening.toFixed(1)}</strong>
      </div>
    </div>

    {#if stats.surfaces.length > 0}
      <section class="surfaces">
        <h2 class="t-label">{translate(lang, 'stats.bySurface')}</h2>
        <div class="surface-list glass-panel">
          {#each stats.surfaces as s (`${s.surface}-${s.detail}`)}
            {@const pct = s.launched > 0 ? Math.round((s.finished / s.launched) * 100) : 0}
            <div class="surface-row">
              <div class="surface-name">
                <strong>{s.surface}</strong>
                {#if s.detail}
                  <span class="detail">{s.detail}</span>
                {/if}
              </div>
              <div class="surface-bar">
                <div class="surface-fill" style:width={`${Math.max(4, pct)}%`}></div>
              </div>
              <span class="surface-num t-tabular">
                {s.finished} / {s.launched}
              </span>
            </div>
          {/each}
        </div>
      </section>
    {/if}
  {/if}
</div>

<style>
  .stats-screen {
    padding: calc(var(--nav-height) + var(--s24)) var(--gutter) var(--s64);
    display: flex;
    flex-direction: column;
    gap: var(--s24);
    max-width: 1080px;
  }

  .head {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: var(--s16);
  }

  .head h1 {
    margin: 4px 0 0;
  }

  .window-tabs {
    display: flex;
    gap: 8px;
  }

  .kpi-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(185px, 1fr));
    gap: var(--s16);
  }

  .kpi {
    padding: 18px 20px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .kpi-val {
    font-family: var(--font-display);
    font-size: 30px;
    font-weight: 700;
    color: var(--white);
    line-height: 1.1;
  }

  .kpi-sub {
    font-size: 15px;
    font-weight: 500;
    color: var(--accent);
    margin-left: 4px;
  }

  .surfaces {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .surfaces h2 {
    margin: 0;
  }

  .surface-list {
    overflow: hidden;
  }

  .surface-row {
    display: grid;
    grid-template-columns: minmax(180px, 1.3fr) 1fr auto;
    align-items: center;
    gap: 16px;
    padding: 13px 18px;
    border-bottom: 1px solid var(--glass-rule);
    font-size: 14px;
  }

  .surface-row:last-child {
    border-bottom: none;
  }

  .surface-name {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
  }

  .detail {
    font-size: 12.5px;
    color: var(--text-muted);
  }

  .surface-bar {
    height: 6px;
    border-radius: var(--radius-pill);
    background: var(--glass-control);
    overflow: hidden;
  }

  .surface-fill {
    height: 100%;
    border-radius: var(--radius-pill);
    background: var(--accent);
  }

  .surface-num {
    font-size: 13px;
    color: var(--text-secondary);
    min-width: 58px;
    text-align: right;
  }

  .empty {
    padding: var(--s40);
    text-align: center;
    color: var(--text-secondary);
  }
</style>
