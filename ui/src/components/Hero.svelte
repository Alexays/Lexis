<script lang="ts">
  import type { Snippet } from 'svelte';
  import { formatDuration, mediaMarks } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { DetailResponse, Lang, TitleItem, TitleMedia } from '../lib/types.ts';
  import Logo from './Logo.svelte';
  import Scores from './Scores.svelte';

  interface Props {
    lang: Lang;
    item: TitleItem;
    /** Null while it is read: its lines keep their room. */
    data: DetailResponse | null;
    /** Said first on the line of facts: the episode to carry on with. */
    lead?: string;
    media?: TitleMedia | null;
    /** The scores stand elsewhere on the screen. */
    scored?: boolean;
    children?: Snippet;
  }

  let { lang, item, data, lead = '', media = data?.detail.media ?? null, scored = true, children }: Props = $props();

  let seasons = $derived(new Set(data?.episodes.map((e) => e.season).filter(Boolean)).size);
  let words = $derived(
    [
      item.year,
      data?.detail.genres.slice(0, 2).join(', '),
      item.kind === 'movie' && data ? formatDuration(data.detail.runtime_secs, lang) : '',
      seasons > 1 ? translate(lang, 'detail.seasonCount', { n: seasons }) : '',
    ].filter(Boolean),
  );
</script>

<Logo titleId={item.id} name={item.name} />
<div class="facts t-tabular">
  {#if lead}<strong>{lead}</strong>{/if}
  {#if data && scored}<Scores {lang} detail={data.detail} />{/if}
  {#each words as word (word)}<span>{word}</span>{/each}
  {#each mediaMarks(media) as mark (mark)}<span class="tag">{mark}</span>{/each}
</div>
{@render children?.()}

<style>
  .facts {
    margin-top: 2rem;
    min-height: 2.125rem;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 1.625rem;
    font-size: 1.5625rem;
    font-weight: 500;
    color: var(--text-secondary);
  }

  strong {
    font-weight: 600;
    color: var(--white);
  }

  .tag {
    display: grid;
    place-items: center;
    height: 2.125rem;
    padding: 0 0.6875rem;
    border-radius: var(--radius-badge);
    box-shadow: inset 0 0 0 1.5px rgb(255 255 255 / 0.28);
    font-size: 1.1875rem;
    font-weight: 650;
  }

  .tag + .tag {
    margin-left: -1rem;
  }

  @media (max-width: 600px) {
    .facts {
      justify-content: center;
      gap: 0.5rem 1.25rem;
    }
  }
</style>
