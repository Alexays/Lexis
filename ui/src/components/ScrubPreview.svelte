<script lang="ts">
  import { formatTimecode } from '../lib/format.ts';
  import { frameReader } from '../lib/frameReader.ts';

  interface Props {
    src: string;
    /** Where the needle is, in seconds. */
    at: number;
  }

  let { src, at }: Props = $props();

  let canvas: HTMLCanvasElement;
  let drawn = $state(false);

  $effect(() => {
    const reader = frameReader(src);
    let busy = false;
    let last = -1;
    // the needle outruns the decoder: each read takes where it is by then
    async function follow() {
      if (busy) return;
      busy = true;
      try {
        while (at !== last) {
          const next = at;
          await reader.read(canvas, next, Math.round(canvas.offsetWidth * Math.min(devicePixelRatio, 2)));
          last = next;
          drawn = true;
        }
        busy = false;
      } catch {
        // a film the helper cannot read leaves the time alone, and stays busy
        drawn = false;
      }
    }
    $effect(() => {
      void at;
      void follow();
    });
    return () => reader.release();
  });
</script>

<div class="preview">
  <canvas bind:this={canvas} class:drawn></canvas>
  <span class="t-tabular">{formatTimecode(at)}</span>
</div>

<style>
  /* over the needle, held inside the bar's ends */
  .preview {
    position: absolute;
    bottom: calc(100% + 1.25rem);
    left: 0;
    display: grid;
    justify-items: center;
    gap: 0.75rem;
    translate: clamp(0px, calc(var(--played) * 100cqw - 50%), calc(100cqw - 100%));
    font-size: 1.75rem;
    font-weight: 600;
    color: var(--white);
    pointer-events: none;
    animation: rise 180ms var(--ease-out, ease-out);
  }

  canvas {
    width: 26rem;
    aspect-ratio: 16 / 9;
    object-fit: cover;
    border-radius: 1rem;
    background: rgb(0 0 0 / 0.5);
    box-shadow:
      0 0 0 1px rgb(255 255 255 / 0.18),
      0 1rem 2.5rem rgb(0 0 0 / 0.5);
  }

  canvas:not(.drawn) {
    visibility: hidden;
  }

  @keyframes rise {
    from {
      opacity: 0;
    }
  }
</style>
