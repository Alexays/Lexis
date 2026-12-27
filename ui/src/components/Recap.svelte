<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatDuration } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import { spoilers } from '../lib/spoilers.svelte.ts';
  import type { EpisodeRef, Lang, TitleItem } from '../lib/types.ts';
  import Logo from './Logo.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    lang: Lang;
    item: TitleItem;
    /** The last episodes seen, in order. */
    seen: EpisodeRef[];
    next: EpisodeRef;
    /** When the series was left, in unix seconds. */
    leftAt: number;
    onPlay: () => void;
    onAll: () => void;
  }

  let { lang, item, seen, next, leftAt, onPlay, onAll }: Props = $props();

  let when = $derived.by(() => {
    const days = (Date.now() / 1000 - leftAt) / 86_400;
    const ago = new Intl.RelativeTimeFormat(lang);
    if (days < 60) return ago.format(-Math.round(days / 7), 'week');
    return days < 350 ? ago.format(-Math.round(days / 30.4), 'month') : ago.format(-Math.round(days / 365), 'year');
  });
  let length = $derived.by(() => {
    const secs = next.runtime_secs - next.resume_position_secs;
    if (secs <= 0) return '';
    const time = new Date(Date.now() + secs * 1000).toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' });
    return translate(lang, 'recap.length', { length: formatDuration(secs, lang), time });
  });
</script>

{#snippet scene(episode: EpisodeRef, heading: string, words: string, masked = false)}
  <li>
    <span class="still highlight">
      <img class:masked-still={masked} src={api.artworkUrl('still', episode.file_id)} alt="" decoding="async" onerror={(e) => ((e.currentTarget as HTMLImageElement).hidden = true)} />
    </span>
    <h3>{heading}</h3>
    <p>{words}</p>
  </li>
{/snippet}

<div class="veil"></div>
<section class="recap">
  <div class="logo"><Logo titleId={item.id} name={item.name} /></div>
  <p class="left">{translate(lang, 'recap.left', { season: seen[seen.length - 1].season ?? '', when })}</p>
  <div class="actions" data-focus-section="head">
    <!-- svelte-ignore a11y_autofocus -->
    <button type="button" class="btn answer" autofocus data-focus-key="recap:play" onclick={onPlay}>
      <Icon name="play" />
      {translate(lang, next.resume_position_secs > 0 ? 'recap.resume' : 'recap.play', { episode: next.episode ?? '' })}
    </button>
    <button type="button" class="btn" data-focus-key="recap:all" onclick={onAll}>{translate(lang, 'recap.all')}</button>
  </div>
  <h2>{translate(lang, 'recap.title')}</h2>
  <ol>
    {#each seen as episode (episode.file_id)}
      {@render scene(episode, `${episode.episode}. ${episode.title}`, episode.summary)}
    {/each}
    {@render scene(next, translate(lang, 'recap.next'), length, spoilers.hide && !next.watched)}
  </ol>
</section>

<style>
  .veil {
    position: fixed;
    inset: 0;
    z-index: -1;
    background:
      linear-gradient(0deg, rgb(var(--ink)) 20%, rgb(var(--ink) / 0.82) 46%, transparent 74%),
      linear-gradient(90deg, rgb(var(--ink) / 0.6), transparent 60%);
  }

  .recap {
    padding: 4rem var(--gutter);
  }

  /* the words under it stay at their height whatever the lettering */
  .logo {
    height: 13.5rem;
    --logo-w: 18.125rem;
    --logo-h: 10.5rem;
    --logo-type: 3.75rem;
  }

  .left {
    margin: 1.875rem 0 1.75rem;
    font-size: 1.75rem;
    line-height: 1.3;
    color: var(--text-secondary);
  }

  .actions {
    display: flex;
    gap: 1.125rem;
  }

  .btn {
    min-height: 4.875rem;
    gap: 0.875rem;
    padding: 0 2.25rem;
    font-size: 1.625rem;
    font-weight: 600;
  }

  h2 {
    margin: 5.375rem 0 1.625rem;
    font-size: 2.125rem;
    font-weight: 700;
    letter-spacing: -0.028em;
    line-height: 1.3;
  }

  ol {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 2rem;
  }

  .still {
    position: relative;
    display: block;
    aspect-ratio: 412 / 234;
    border-radius: 1.25rem;
    overflow: hidden;
    background: var(--bg-1);
  }

  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  h3 {
    margin: 1.125rem 0 0.375rem;
    font-size: 1.625rem;
    font-weight: 620;
    letter-spacing: -0.02em;
    line-height: 1.3;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  li p {
    margin: 0;
    font-size: 1.5rem;
    line-height: 1.4;
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  /* beside the button that goes back, which only a finger or a pointer has */
  @media (min-width: 901px) and (any-pointer: fine), (min-width: 901px) and (any-pointer: coarse) {
    .logo {
      margin-left: 6.5rem;
    }
  }

  @media (max-width: 900px) {
    .veil {
      position: absolute;
      height: 100vh;
      background: linear-gradient(0deg, rgb(var(--ink)) 45%, rgb(var(--ink) / 0.6) 72%, transparent);
    }

    .recap {
      padding-top: 9rem;
    }

    h2 {
      margin-top: 4rem;
    }

    ol {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      row-gap: 2.5rem;
    }
  }

  @media (max-width: 600px) {
    .left {
      text-align: center;
      text-wrap: balance;
    }

    .actions {
      flex-wrap: wrap;
    }

    .btn {
      flex: 1 0 100%;
    }

    ol {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
