<script lang="ts">
  import { api } from '../lib/api.ts';
  import { screenRead } from '../lib/focus.ts';
  import { formatTimecode } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang, RecoStats, SurfaceStat } from '../lib/types.ts';

  interface Props {
    lang: Lang;
  }

  let { lang }: Props = $props();

  const DAYS = [7, 30, 90];

  let windows = $state.raw<RecoStats[] | null>(null);
  let encoder = $state('');
  let loaded = $state(false);

  $effect(() => {
    void (async () => {
      const [stats, sources] = await Promise.all([
        Promise.all(DAYS.map((d) => api.stats(d))).catch(() => null),
        api.sources().catch(() => null),
      ]);
      windows = stats;
      encoder = sources?.encoder ?? '';
      loaded = true;
    })();
  });

  // the longest window holds every surface the shorter ones do; a home row is named by the kind of its reason
  let surfaces = $derived(windows?.[DAYS.length - 1].surfaces ?? []);
  const name = (row: SurfaceStat) => {
    const surface = translate(lang, `stats.surface.${row.surface}`);
    return row.detail ? `${surface}, ${translate(lang, `stats.reason.${row.detail}`)}` : surface;
  };

  // the other encoder, and the pass that re-embeds the library with it
  async function switchEncoder() {
    const next = encoder === 'base' ? 'small' : 'base';
    try {
      encoder = (await api.downloadEmbeddings(next)).encoder;
    } catch {
      // the switch was refused: the encoder in use stays shown
    }
  }
</script>

{#snippet line(label: string, cells: string[], head = false)}
  <div role="row" class={['line', head && 'head']} tabindex={head ? undefined : 0}>
    <span role="rowheader">{label}</span>
    {#each cells as cell, i (i)}<span role={head ? 'columnheader' : 'cell'} class="t-tabular">{cell}</span>{/each}
  </div>
{/snippet}

<div class="stats-screen" use:screenRead={!loaded}>
  <header class="section-head">
    <h1 class="t-display">{translate(lang, 'stats.title')}</h1>
    <span>{translate(lang, 'stats.head')}</span>
  </header>

  {#if windows}
    <div class="table" role="table" aria-label={translate(lang, 'stats.title')}>
      {@render line('', DAYS.map((n) => translate(lang, 'stats.days', { n })), true)}
      {@render line(translate(lang, 'stats.launches'), windows.map((w) => String(w.launches)))}
      {@render line(translate(lang, 'stats.finished'), windows.map((w) => `${w.finished} / ${w.launches}`))}
      {@render line(translate(lang, 'stats.trio'), windows.map((w) => `${w.trio_accepted} / ${w.trio_evenings}`))}
      {@render line(
        translate(lang, 'stats.decision'),
        windows.map((w) => (w.median_decision_secs == null ? '-' : formatTimecode(w.median_decision_secs))),
      )}
      {@render line(
        translate(lang, 'stats.deferrals'),
        windows.map((w) => w.deferrals_per_evening.toLocaleString(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 1 })),
      )}
      {#if surfaces.length > 0}
        {@render line(translate(lang, 'stats.bySurface'), DAYS.map(() => ''), true)}
      {/if}
      {#each surfaces as row (`${row.surface}-${row.detail}`)}
        {@render line(
          name(row),
          windows.map((w) => {
            const found = w.surfaces.find((s) => s.surface === row.surface && s.detail === row.detail);
            return `${found?.finished ?? 0} / ${found?.launched ?? 0}`;
          }),
        )}
      {/each}
    </div>

    {#if encoder}
      <button type="button" class="btn encoder" onclick={switchEncoder}>
        <span>{translate(lang, 'stats.encoder')}</span>
        <span>{translate(lang, `stats.encoder.${encoder}`)}</span>
      </button>
      <p class="note">{translate(lang, 'stats.encoder.note')}</p>
    {/if}
  {/if}
</div>

<style>
  .stats-screen {
    padding: var(--s64) var(--gutter);
  }

  .table {
    padding-top: var(--s40);
  }

  /* SwiftUI's line boxes for the body and label faces, the rule drawn over the line's last point */
  .line {
    display: grid;
    grid-template-columns: 1fr repeat(3, 260px);
    padding: var(--s16);
    font-size: var(--type-body);
    line-height: 35px;
    color: var(--text);
    border-radius: var(--radius-card);
    box-shadow: inset 0 -1px 0 var(--glass-rule);
    outline: none;
    white-space: nowrap;
  }

  .line > span + span {
    text-align: right;
  }

  .line:is(:focus-visible, :hover) {
    background: rgba(255, 255, 255, 0.1);
  }

  .head {
    font-size: var(--type-label);
    font-weight: 600;
    line-height: 24px;
    color: var(--text-muted);
  }

  .line + .head {
    margin-top: var(--s40);
  }

  .encoder {
    width: 100%;
    margin-top: var(--s40);
    justify-content: space-between;
    font-size: var(--type-body);
  }

  .note {
    margin: var(--s16) 0 0;
    color: var(--text-muted);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }
</style>
