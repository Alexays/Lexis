<script lang="ts">
  import { api } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang } from '../lib/types.ts';
  import Icon from './Icon.svelte';
  import Wait from './Wait.svelte';

  interface Props {
    lang: Lang;
    session: ReturnType<typeof api.trailer>;
    /** Called once its stop is answered, as the player's. */
    onStopped: () => void;
    onClose: (failed: boolean) => void;
  }

  let { lang, session, onStopped, onClose }: Props = $props();

  const SKIP = 10;

  let dialog: HTMLDialogElement | undefined;
  let video = $state<HTMLVideoElement>();
  let waiting = $state(true);
  let paused = $state(false);
  let failed = false;

  // where it is, told while it is paused and a while after a skip
  const TOLD = 1500;
  let skipped = $state(false);
  let at = $state(0);
  let telling = 0;
  let told = $derived(paused || skipped);

  function tell() {
    if (told && video) at = video.currentTime / video.duration || 0;
  }

  function skip(by: number) {
    video!.currentTime += by;
    skipped = true;
    tell();
    clearTimeout(telling);
    telling = window.setTimeout(() => (skipped = false), TOLD);
  }

  function fail() {
    failed = true;
    dialog?.close();
  }

  $effect(() => {
    const asked = session;
    dialog?.showModal();
    asked.catch(fail);
    // left while it was still opening, the session is stopped once it has opened
    const stopped = onStopped;
    return () => void asked.then((s) => api.stop({ sessionId: s.session_id })).then(stopped, stopped);
  });

  // as the player does: the decoder goes even if the detached video survives
  const release = (v: HTMLVideoElement) => () => {
    v.removeAttribute('src');
    v.load();
  };

  function onKeyDown(e: KeyboardEvent) {
    if (!video) return;
    if (e.key === 'Enter' || e.key === ' ') {
      if (e.repeat) return;
      if (video.paused) void video.play().catch(() => {});
      else video.pause();
    } else if (e.key === 'ArrowLeft') skip(-SKIP);
    else if (e.key === 'ArrowRight') skip(SKIP);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }
</script>

<!-- back closes it, as any dialog; a click does too: a touch screen has no back key -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog
  bind:this={dialog}
  tabindex="-1"
  aria-label={translate(lang, 'detail.trailer')}
  onkeydown={onKeyDown}
  onclick={() => dialog?.close()}
  onclose={() => onClose(failed)}
>
  {#await session then played}
    <!-- svelte-ignore a11y_media_has_caption -->
    <video
      bind:this={video}
      {@attach release}
      src={api.mediaUrl(played)}
      autoplay
      playsinline
      onplay={() => (paused = false)}
      onpause={() => {
        paused = true;
        tell();
      }}
      ontimeupdate={tell}
      onwaiting={() => (waiting = true)}
      oncanplay={() => (waiting = false)}
      onended={() => dialog?.close()}
      onerror={fail}
    ></video>
  {:catch}{/await}
  {#if waiting && !paused}<Wait {lang} />{/if}
  <div class="place" class:told aria-hidden="true">
    <Icon name={paused ? 'pause' : 'play'} />
    <span class="track"><span class="fill" style:transform={`scaleX(${at})`}></span></span>
  </div>
</dialog>

<style>
  dialog {
    width: 100vw;
    max-width: none;
    height: 100vh;
    max-height: none;
    margin: 0;
    padding: 0;
    border: none;
    background: #000;
    animation: appear var(--dur-overlay-out) ease-out;
  }

  dialog[open] {
    display: grid;
    place-items: center;
  }

  video {
    width: 100vw;
    height: 100vh;
  }

  .place {
    --icon: 2rem;
    position: absolute;
    inset: auto 0 0;
    display: flex;
    align-items: center;
    gap: var(--s24);
    padding: 6rem var(--gutter) var(--overscan);
    background: linear-gradient(0deg, rgb(0 0 0 / 0.6), transparent);
    color: var(--white);
    opacity: 0;
    transition: opacity var(--dur-focus) ease-out;
  }

  .told {
    opacity: 1;
  }

  .track {
    flex: 1;
    height: 0.5rem;
    border-radius: var(--radius-pill);
    background: rgb(255 255 255 / 0.26);
    overflow: hidden;
  }

  .fill {
    display: block;
    height: 100%;
    background: var(--white);
    transform-origin: left;
  }
</style>
