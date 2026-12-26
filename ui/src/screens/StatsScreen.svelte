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
    <span>{translate(lang, 'settings.recoStatsSummary')}</span>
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
    grid-template-columns: 1fr repeat(3, 16.25rem);
    padding: var(--s16);
    font-size: var(--type-body);
    line-height: 2.1875rem;
    color: var(--text);
    box-shadow: inset 0 -1px 0 var(--glass-rule);
    outline: none;
    white-space: nowrap;
  }

  .line > span + span {
    text-align: right;
  }

  .line:focus-visible {
    border-radius: var(--radius-badge);
    background: var(--lit);
    color: var(--on-white);
  }

  .head {
    font-size: var(--type-label);
    font-weight: 600;
    line-height: 1.5rem;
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
    line-height: 1.35;
  }

  /* the title stands beside the round Back a finger or a pointer is given, on its middle */
  @media (any-pointer: fine), (any-pointer: coarse) {
    .stats-screen {
      padding-top: calc(var(--pill-top) + 1.625rem - 0.51 * var(--type-display));
    }

    .section-head {
      padding-left: 6rem;
    }
  }

  @media (max-width: 900px) {
    .line {
      grid-template-columns: minmax(0, 1fr) repeat(3, 11rem);
    }

    .encoder {
      min-height: 4.4rem;
    }
  }

  @media (max-width: 600px) {
    .section-head {
      flex-direction: column;
      align-items: flex-start;
      gap: 0;
    }

    .section-head span {
      white-space: normal;
    }

    .line {
      grid-template-columns: minmax(0, 1fr) repeat(3, 6.75rem);
      align-items: center;
      padding-inline: var(--s8);
      font-size: var(--type-caption);
      line-height: 1.3;
    }

    .line > :first-child {
      white-space: normal;
    }

    /* a heading with no figures beside it */
    .line + .head > :first-child {
      grid-column: 1 / -1;
    }

    .line + .head > :not(:first-child) {
      display: none;
    }

    .encoder {
      flex-direction: column;
      align-items: flex-start;
      gap: var(--s8);
      border-radius: var(--radius-card);
      white-space: normal;
      text-align: left;
    }
  }
</style>
