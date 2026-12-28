<script lang="ts">
  import { api } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang } from '../lib/types.ts';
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
    } else if (e.key === 'ArrowLeft') video.currentTime -= SKIP;
    else if (e.key === 'ArrowRight') video.currentTime += SKIP;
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
      onpause={() => (paused = true)}
      onwaiting={() => (waiting = true)}
      oncanplay={() => (waiting = false)}
      onended={() => dialog?.close()}
      onerror={fail}
    ></video>
  {:catch}{/await}
  {#if waiting && !paused}<Wait {lang} />{/if}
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
</style>
