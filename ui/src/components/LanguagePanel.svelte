<script lang="ts">
  import type { Snippet } from 'svelte';
  import { trackNames } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { LanguageChoice } from '../lib/language.ts';
  import type { Lang } from '../lib/types.ts';

  interface Track {
    index: number;
    label: string;
    language: string;
  }

  interface Props {
    lang: Lang;
    choices: LanguageChoice[];
    audio: (Track & { enabled: boolean })[];
    subtitles: (Track & { showing: boolean })[];
    /** An episode's choice is kept for its series. */
    series: boolean;
    onChoose: (choice: LanguageChoice) => void;
    onAudio: (index: number) => void;
    onSubtitle: (index: number | null) => void;
    /** How the subtitles look and when they show. */
    settings: Snippet;
  }

  let { lang, choices, audio, subtitles, series, onChoose, onAudio, onSubtitle, settings }: Props = $props();

  let panel: HTMLDivElement;
  let view = $state<'sentences' | 'tracks' | 'subtitles'>('sentences');

  /** Up one level; false on the first. */
  export function back(): boolean {
    if (view === 'sentences') return false;
    const from = view;
    view = 'sentences';
    queueMicrotask(() => panel.querySelector<HTMLElement>(`[data-view="${from}"]`)?.focus());
    return true;
  }

  // each view starts the remote on the choice in use
  function show(next: typeof view) {
    view = next;
    queueMicrotask(() => land());
  }
  const land = () => (panel.querySelector<HTMLElement>('[aria-current]') ?? panel.querySelector('button'))?.focus();
  $effect(land);
</script>

{#snippet row(title: string, detail: string, on: boolean, pick: () => void)}
  <button type="button" class="row lit" aria-current={on || undefined} onclick={pick}>
    <span class="said">
      <span class="title">{title}</span>
      {#if detail}<span class="detail">{detail}</span>{/if}
    </span>
    {#if on}<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12.5l5 5L19.5 7" /></svg>{/if}
  </button>
{/snippet}

{#snippet further(to: 'tracks' | 'subtitles', label: string, count: string)}
  <button type="button" class="row further lit" data-view={to} onclick={() => show(to)}>
    <span class="said">{label}</span>
    <span class="detail">{count}</span>
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M9 6l6 6-6 6" /></svg>
  </button>
{/snippet}

<div class="language glass-panel" role="dialog" aria-label={translate(lang, 'player.languageAsk')} bind:this={panel}>
  {#if view === 'sentences'}
    <h2>{translate(lang, 'player.languageAsk')}</h2>
    {#each choices as c (c.title)}
      {@render row(c.title, c.detail, c.current, () => onChoose(c))}
    {/each}
    <hr />
    {@render further('tracks', translate(lang, 'player.allTracks'), String(audio.length + subtitles.length))}
    {@render further('subtitles', translate(lang, 'player.adjustSubtitles'), '')}
    <p>{translate(lang, series ? 'player.rememberedSeries' : 'player.rememberedFilms')}</p>
  {:else if view === 'tracks'}
    {@const audioNames = trackNames(audio, lang)}
    {@const subtitleNames = trackNames(subtitles, lang)}
    <h2>{translate(lang, 'player.audio')}</h2>
    {#each audio as t, i (t.index)}
      {@render row(audioNames[i], '', t.enabled, () => onAudio(t.index))}
    {:else}
      {@render row(translate(lang, 'player.noTracks'), '', true, () => {})}
    {/each}
    <h2>{translate(lang, 'player.subtitles')}</h2>
    {@render row(translate(lang, 'player.subtitlesOff'), '', subtitles.every((t) => !t.showing), () => onSubtitle(null))}
    {#each subtitles as t, i (t.index)}
      {@render row(subtitleNames[i], '', t.showing, () => onSubtitle(t.index))}
    {/each}
  {:else}
    <h2>{translate(lang, 'player.adjustSubtitles')}</h2>
    <div class="settings">{@render settings()}</div>
  {/if}
</div>

<style>
  .language {
    position: absolute;
    top: 11.75rem;
    right: var(--gutter);
    width: min(46.5rem, 100% - 2 * var(--gutter));
    max-height: calc(100% - 11.75rem - var(--overscan));
    overflow: hidden auto;
    overscroll-behavior: contain;
    scrollbar-width: none;
    padding: 2.25rem 1.5rem 1.5rem;
    border-radius: 2.5rem;
    animation: language-in 350ms var(--ease-calm);
  }

  @keyframes language-in {
    from {
      opacity: 0;
      transform: translateX(1.5rem);
    }
  }

  h2 {
    margin: 0;
    padding: 0 1.75rem 1.25rem;
    font-family: var(--font-display);
    font-size: 2.5rem;
    font-weight: 700;
    letter-spacing: -0.03em;
    line-height: 1.3;
    color: var(--white);
  }

  .row + h2 {
    padding-top: 1.75rem;
  }

  .row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 1.375rem;
    padding: 1.25rem 1.75rem;
    border-radius: 1.5rem;
    text-align: left;
    color: var(--text);
    /* a full row turns white where it stands */
    --focus-wide: 1;
  }

  .said {
    flex: 1;
    min-width: 0;
  }

  .title,
  .said .detail {
    display: block;
    line-height: 1.3;
  }

  .title {
    font-size: 1.875rem;
    font-weight: 650;
    letter-spacing: -0.022em;
  }

  .detail {
    font-size: 1.4375rem;
    font-weight: 500;
    color: var(--text-secondary);
  }

  .said .detail {
    margin-top: 0.1875rem;
  }

  .row:focus-visible .detail {
    color: #4a4e58;
  }

  @media (hover: hover) {
    .row:hover .detail {
      color: #4a4e58;
    }
  }

  svg {
    flex: none;
    width: 1.625rem;
    height: 1.625rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  hr {
    height: 1px;
    margin: 1.125rem 1.75rem;
    border: 0;
    background: rgb(255 255 255 / 0.14);
  }

  .further {
    gap: 0.75rem;
    padding-block: 0.875rem;
    font-size: 1.625rem;
    font-weight: 550;
    line-height: 1.3;
  }

  .further .detail {
    font-size: inherit;
  }

  p {
    margin: 0;
    padding: 1.125rem 1.75rem 0.5rem;
    font-size: 1.5rem;
    font-weight: 500;
    line-height: 1.3;
    color: var(--text-secondary);
  }

  .settings {
    display: grid;
    gap: 1rem;
    padding: 0 1.75rem 1rem;
    font-size: var(--type-caption);
    color: var(--text-secondary);
  }

  @media (max-width: 900px) {
    .row {
      min-height: 4.4rem;
    }
  }

  /* a sheet at the foot of the phone */
  @media (max-width: 600px) {
    .language {
      position: fixed;
      z-index: 4;
      top: auto;
      left: 1.2rem;
      right: 1.2rem;
      bottom: calc(1.2rem + env(safe-area-inset-bottom));
      width: auto;
      max-height: 70%;
      animation-name: sheet-in;
    }

    @keyframes sheet-in {
      from {
        opacity: 0;
        transform: translateY(2.4rem);
      }
    }
  }

  @media (max-height: 500px) {
    .language {
      top: 1.6rem;
      max-height: calc(100% - 3.2rem);
    }
  }
</style>
