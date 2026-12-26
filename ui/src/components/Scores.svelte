<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Lang, TitleDetail } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    detail: Pick<TitleDetail, 'scores'>;
    /** A panel of every score, instead of the first few on a line. */
    panel?: boolean;
  }

  let { lang, detail, panel = false }: Props = $props();

  // the scores known best first; each is held out of ten and said as its source says it
  const ORDER = ['imdb critic', 'imdb audience', 'rottentomatoes critic', 'rottentomatoes audience', 'themoviedb critic', 'themoviedb audience', 'metacritic critic', 'metacritic audience'];
  let scores = $derived(
    detail.scores
      .map((s) => ({ ...s, key: `${s.source} ${s.kind}` }))
      .filter((s) => ORDER.includes(s.key))
      .sort((a, b) => ORDER.indexOf(a.key) - ORDER.indexOf(b.key))
      .slice(0, panel ? undefined : 3)
      .map(({ key, source, kind, value }) => {
        const share = source === 'rottentomatoes';
        const hundred = share || source === 'metacritic';
        return {
          key,
          label: translate(lang, kind === 'critic' ? 'detail.critics' : 'detail.audience'),
          mark: share ? (kind === 'critic' ? 'tomato' : 'popcorn') : source,
          // Rotten Tomatoes' own line between fresh and rotten
          rotten: share && value < 6,
          value: hundred
            ? String(Math.round(value * 10))
            : value.toLocaleString(lang, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
          unit: share ? '%' : hundred ? '/100' : '/10',
        };
      }),
  );
  const NAMES: Record<string, string> = { imdb: 'IMDb', themoviedb: 'TMDB', metacritic: 'MC' };
</script>

{#snippet mark(name: string, rotten: boolean)}
  {#if name === 'tomato'}
    <svg viewBox="0 0 24 24" role="img" aria-label="Rotten Tomatoes" class:rotten><path d="M12 6.4c5.7 0 9 3 9 7.6S17.3 22 12 22s-9-3.4-9-8 3.3-7.6 9-7.6z" fill="#fa3c20" /><path d="M12 8.2 7.3 9.3l1.5-3L5.6 4.4 10 4.5 12.2 2l.7 2.9 4.7-.5-3.2 2.2 1.2 2.5z" fill="#3fae49" /></svg>
  {:else if name === 'popcorn'}
    <svg viewBox="0 0 24 24" role="img" aria-label="Rotten Tomatoes" class:rotten><path d="M5 10h14l-2 12H7z" fill="#fa3c20" /><path d="M9 10h2.2l.3 12H9.6zM13 10h2.2l-.7 12h-1.9z" fill="#fff" /><path d="M4.5 10.5a2.7 2.7 0 0 1 1.6-4.7 3.3 3.3 0 0 1 5-2.3 3.3 3.3 0 0 1 5.6 1.3 2.9 2.9 0 0 1 2.9 5.7z" fill="#ffd75e" /></svg>
  {:else}
    <em class={name}>{NAMES[name]}</em>
  {/if}
{/snippet}

{#if scores.length > 0}
  {#if panel}
    <dl class="scores glass-panel">
      {#each scores as s (s.key)}
        <div>
          <span class="mark">{@render mark(s.mark, s.rotten)}</span>
          <dt>{s.label}</dt>
          <dd class="t-tabular">{s.value}<small>{s.unit}</small></dd>
        </div>
      {/each}
    </dl>
  {:else}
    {#each scores as s (s.key)}
      <span class="score t-tabular" title={s.label}>{@render mark(s.mark, s.rotten)}{s.value}{s.unit === '%' ? ' %' : ''}</span>
    {/each}
  {/if}
{/if}

<style>
  svg {
    display: block;
    width: 1.6875rem;
    height: 1.6875rem;
  }

  .rotten {
    filter: grayscale(1);
  }

  em {
    font-style: normal;
    font-size: 1.0625rem;
    font-weight: 800;
    letter-spacing: -0.02em;
    line-height: 1.15;
    padding: 0.1875rem 0.4375rem;
    border-radius: 0.375rem;
  }

  .imdb {
    background: #f5c518;
    color: #111;
  }

  .themoviedb {
    background: linear-gradient(90deg, #8fd0a5, #1fb5de);
    color: #08202c;
  }

  .metacritic {
    background: #fc3;
    color: #111;
  }

  .score {
    display: inline-flex;
    align-items: center;
    gap: 0.6875rem;
    font-weight: 600;
    color: var(--white);
  }

  .scores {
    margin: 0;
    width: 25rem;
    padding: 0.75rem;
  }

  .scores > div {
    display: grid;
    grid-template-columns: 3.75rem 1fr auto;
    align-items: center;
    gap: 1rem;
    padding: 1.125rem 1.25rem;
  }

  .scores > div + div {
    box-shadow: 0 -1px 0 rgb(255 255 255 / 0.12);
  }

  .scores svg {
    width: 2.5rem;
    height: 2.5rem;
  }

  dt {
    font-size: var(--type-caption);
    color: var(--text-secondary);
  }

  dd {
    margin: 0;
    font-size: 2.5rem;
    font-weight: 600;
    letter-spacing: -0.035em;
    color: var(--white);
  }

  small {
    margin-left: 0.1875rem;
    font-size: 1.375rem;
    font-weight: 500;
    letter-spacing: 0;
    color: var(--text-muted);
  }

  @media (max-width: 900px) {
    .scores {
      width: 100%;
      display: flex;
    }

    .scores > div {
      flex: 1;
      grid-template-columns: auto;
      justify-items: center;
      gap: 0.5rem;
      padding: 0.75rem 0.25rem;
    }

    .mark {
      height: 2.5rem;
      display: grid;
      place-items: center;
    }

    dt {
      order: 1;
      font-size: 1.25rem;
    }

    dd {
      font-size: 2rem;
    }

    small {
      font-size: 1.125rem;
    }

    .scores > div + div {
      box-shadow: -1px 0 0 rgb(255 255 255 / 0.12);
    }
  }
</style>
