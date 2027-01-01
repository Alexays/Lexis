<script lang="ts">
  import { fade } from 'svelte/transition';
  import { api } from '../lib/api.ts';
  import { formatDuration, formatEpisodeLabel } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import { picture } from '../lib/picture.ts';
  import { spoilers, still } from '../lib/spoilers.svelte.ts';
  import type { EpisodeRef, Lang } from '../lib/types.ts';
  import Icon from './Icon.svelte';

  interface Props {
    lang: Lang;
    episode: EpisodeRef;
    /** The minute it is, since 1970. */
    minute: number;
    speed: number;
    /** When the evening usually ends, in unix seconds; null in the daytime. */
    usualEnd: number | null;
    /** Nothing starts without a yes. */
    waits: boolean;
    /** How far the wait for an answer has gone, 0 to 1. */
    elapsed: number;
    /** A finger or a mouse is in use: the credits are pressed rather than gone up to. */
    pointed: boolean;
    clock: (minute: number) => string;
    /** It leaves in a fade: not to the next film, nor where motion is reduced. */
    fades: boolean;
    onYes: () => void;
    onNo: () => void;
    /** Null once the credits are over. */
    onCredits: (() => void) | null;
  }

  let { lang, episode, minute, speed, usualEnd, waits, elapsed, pointed, clock, fades, onYes, onNo, onCredits }: Props = $props();

  let usualMinute = $derived(usualEnd === null ? null : usualEnd / 60);
  let place = $derived(
    episode.season === null || episode.episode === null
      ? formatEpisodeLabel(episode, lang, spoilers.hide)
      : translate(lang, 'home.episodeLong', { season: episode.season, episode: episode.episode }),
  );
  let ends = $derived.by(() => {
    if (episode.runtime_secs <= 0) return '';
    const at = minute + Math.round(episode.runtime_secs / speed / 60);
    const key = usualMinute === null ? 'player.nextLength' : at <= usualMinute ? 'player.nextLengthBefore' : 'player.nextLengthAfter';
    return translate(lang, key, { length: formatDuration(episode.runtime_secs / speed, lang), time: clock(at) });
  });
  let rule = $derived(
    [
      waits ? '' : translate(lang, 'player.nextAlone'),
      usualMinute === null ? '' : translate(lang, 'player.nextWaits', { time: clock(usualMinute) }),
    ]
      .filter(Boolean)
      .join(' '),
  );
  // this large, the series' own picture rather than the episode's out of focus
  let pictures = $derived.by(() => {
    const [own, series] = [still(episode), api.artworkUrl('backdrop', episode.title_id)];
    return spoilers.hide && !episode.watched ? [series, own] : [own, series];
  });
</script>

<div class="next">
  <!-- until the film has grown over it -->
  <div class="still" out:fade={{ duration: fades ? 500 : 0 }}>
    <img
      use:picture={pictures}
      alt=""
    />
  </div>
  <div class="words" out:fade={{ duration: fades ? 250 : 0 }}>
    <h2>{translate(lang, 'player.nextAsk')}</h2>
    <strong>{place}</strong>
    {#if ends}<p class="t-tabular">{ends}</p>{/if}
    <div class="answers">
      <button type="button" class="btn yes" onclick={onYes}>
        {#if !waits}<span class="left" style:transform={`scaleX(${1 - elapsed})`}></span>{/if}
        <Icon name="play" />
        {translate(lang, 'player.nextYes')}
      </button>
      <button type="button" class="btn no" onclick={onNo}>{translate(lang, 'player.nextNo')}</button>
    </div>
    <p class="rule t-tabular">{rule}</p>
  </div>
  <!-- over the film shrunk in its corner; the remote goes up to it (PlayerScreen's keys) -->
  <button type="button" class="credits" tabindex="-1" disabled={!onCredits} out:fade={{ duration: fades ? 250 : 0 }} onclick={() => onCredits?.()}>
    {#if onCredits}{translate(lang, pointed ? 'player.creditsSee' : 'player.creditsUp')}{/if}
  </button>
</div>

<style>
  .still {
    position: absolute;
    inset: 0;
    /* under the film, over the player's black */
    z-index: -1;
    overflow: hidden;
  }

  .still img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .still::after {
    content: '';
    position: absolute;
    inset: 0;
    background:
      linear-gradient(90deg, rgb(6 8 11 / 0.92), rgb(6 8 11 / 0.55) 45%, transparent 75%),
      linear-gradient(0deg, rgb(6 8 11 / 0.8), transparent 50%);
  }

  .words {
    position: absolute;
    left: var(--gutter);
    right: var(--gutter);
    bottom: 5.25rem;
    animation: rise 400ms var(--ease-calm);
  }

  .credits {
    position: absolute;
    top: 8.5rem;
    right: var(--gutter);
    width: 25vw;
    padding-top: calc(25vh + 1.125rem);
    box-sizing: content-box;
    height: 2rem;
    font-size: 1.625rem;
    font-weight: 500;
    color: var(--text-secondary);
    /* once the film is in its corner */
    animation: rise 400ms var(--ease-calm) 350ms backwards;
  }

  .credits:disabled {
    cursor: default;
  }

  h2 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 5.75rem;
    font-weight: 700;
    letter-spacing: -0.045em;
    line-height: 1.02;
    color: var(--white);
  }

  strong {
    display: block;
    margin-top: 1.375rem;
    font-size: 2.125rem;
    font-weight: 600;
    letter-spacing: -0.022em;
    line-height: 1.3;
    color: var(--white);
  }

  p {
    margin: 0.5rem 0 0;
    font-size: 1.75rem;
    font-weight: 500;
    line-height: 1.42;
    color: var(--text-secondary);
  }

  .answers {
    display: flex;
    flex-wrap: wrap;
    gap: 1.125rem;
    margin-top: 2.5rem;
  }

  .btn {
    height: 4.875rem;
    padding: 0 2.25rem;
    font-size: 1.625rem;
    font-weight: 600;
  }

  .no {
    background: var(--glass), rgb(var(--ink) / 0.55);
    backdrop-filter: var(--glass-blur);
    -webkit-backdrop-filter: var(--glass-blur);
    box-shadow: var(--glass-drop), var(--glass-edge);
  }

  .yes {
    position: relative;
    isolation: isolate;
    overflow: hidden;
    gap: 0.875rem;
    background: rgb(255 255 255 / 0.2);
  }

  /* what is left of the wait, a shade that shrinks to the right as the credits run */
  .left {
    position: absolute;
    inset: 0;
    z-index: -1;
    background: rgb(12 22 48 / 0.17);
    transform-origin: right;
    transition: transform 300ms linear;
  }

  .rule {
    margin-top: 1.625rem;
    font-size: 1.5rem;
    line-height: 1.3;
  }

  @media (max-width: 900px) {
    .btn {
      min-height: 4.4rem;
    }
  }

  @media (max-width: 600px) {
    .words {
      bottom: calc(3rem + var(--inset-bottom));
    }

    /* the film keeps its place at the top of the screen */
    .credits {
      top: var(--inset-top);
      right: 0;
      width: 100%;
      padding-top: calc(56.25vw + 1.2rem);
      height: 3.2rem;
      font-size: 1.5rem;
    }

    h2 {
      font-size: 4.4rem;
    }

    strong {
      margin-top: 1rem;
      font-size: 2rem;
    }

    p {
      font-size: 1.6rem;
    }

    .btn {
      font-size: 1.6rem;
      padding: 0 2rem;
    }

    .rule {
      font-size: 1.4rem;
    }
  }
</style>
