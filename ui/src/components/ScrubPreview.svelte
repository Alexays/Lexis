<script lang="ts">
  import { untrack } from 'svelte';
  import { formatTimecode } from '../lib/format.ts';
  import { drawFrame, frameReader } from '../lib/frameReader.ts';

  interface Props {
    src: string;
    /** The film itself, whose picture is the first one there. */
    film: HTMLVideoElement | null;
    /** Where the needle is, where it left from and where the film ends, in seconds. */
    at: number;
    from: number;
    end: number;
    /** What the needle is on, when that has a name. */
    on?: string;
  }

  let { src, film, at, from, end, on }: Props = $props();

  /** The seconds between two pictures. */
  const EACH = 30;
  /** Those kept: the ones in sight and one more at each end. */
  const SLOTS = 7;

  let canvases: HTMLCanvasElement[] = $state([]);
  // which picture each slot holds, and the second it shows
  let held = $state<({ k: number; at: number } | null)[]>(Array(SLOTS).fill(null));
  // a film the helper cannot read has the time alone
  let blind = $state(false);

  // a slot keeps its picture as long as that is in sight, and takes the next one to come in as it goes out
  let tiles = $derived.by(() => {
    const under = Math.round(at / EACH);
    const first = under - (SLOTS - 1) / 2;
    // each picture holds under the needle for most of its time, then makes way: at rest one is always in its place
    const middle = under + 16 * (at / EACH - under) ** 5;
    return Array.from({ length: SLOTS }, (_, slot) => {
      const k = first + ((((slot - first) % SLOTS) + SLOTS) % SLOTS);
      const off = k - middle;
      return { slot, k, off, near: Math.max(0, 1 - Math.abs(off)), there: k >= 0 && (k - 0.5) * EACH <= end, drawn: held[slot]?.k === k };
    });
  });
  let middle = $derived(tiles.reduce((a, b) => (b.near > a.near ? b : a)));
  // the one under the needle is larger, and pushes the others aside
  const place = (t: { off: number; near: number }) =>
    `translateX(calc(${t.off * 1.057 + Math.sign(t.off) * (1 - t.near) * 0.214} * var(--tile))) scale(${1 + 0.43 * t.near})`;
  let gone = $derived(Math.round(at - from));

  /** The picture under the needle, once there is one. */
  export function picture(): HTMLCanvasElement | null {
    return !blind && middle.drawn ? canvases[middle.slot] : null;
  }

  const width = (canvas: HTMLCanvasElement) => Math.round(canvas.offsetWidth * 1.43 * Math.min(devicePixelRatio, 2));

  $effect(() => {
    const reader = frameReader(src);
    let busy = false;
    let seen = -1;

    // under the needle first, to the second once it rests; then its neighbours, the nearest first
    function next() {
      const exact = { ...middle, time: at };
      const off = held[middle.slot]?.at !== at;
      if (!middle.drawn || (off && at === seen)) return exact;
      const bare = tiles.filter((t) => t.there && !t.drawn).sort((a, b) => Math.abs(a.off) - Math.abs(b.off))[0];
      return bare ? { ...bare, time: Math.min(end, bare.k * EACH) } : off ? exact : null;
    }

    // the needle outruns the decoder: each read takes where it is by then
    async function follow() {
      if (busy) return;
      busy = true;
      try {
        for (let tile = next(); tile; tile = next()) {
          seen = at;
          await reader.read(canvases[tile.slot], tile.time, width(canvases[tile.slot]));
          held[tile.slot] = { k: tile.k, at: tile.time };
        }
        busy = false;
      } catch {
        blind = true;
      }
    }

    untrack(() => {
      if (!film || film.readyState < HTMLMediaElement.HAVE_CURRENT_DATA || film.videoWidth === 0) return;
      const { slot, k } = middle;
      if (Math.round(film.currentTime / EACH) !== k) return;
      drawFrame(canvases[slot], film, width(canvases[slot]));
      held[slot] = { k, at: film.currentTime };
    });
    $effect(() => {
      void at;
      void follow();
    });
    return () => reader.release();
  });
</script>

<div class="preview" class:blind>
  <p class="t-tabular"><strong>{formatTimecode(at)}</strong><span>{on ?? `${gone < 0 ? '-' : '+'}${formatTimecode(Math.abs(gone))}`}</span></p>
  <div class="strip" aria-hidden="true">
    {#each tiles as t (t.slot)}
      <canvas
        bind:this={canvases[t.slot]}
        class:drawn={t.drawn}
        style:visibility={t.there ? undefined : 'hidden'}
        style:transform={place(t)}
        style:opacity={t.drawn ? 1 - 0.2 * Math.min(2, Math.abs(t.off)) : 0.3}
        style:z-index={t.near > 0.5 ? 1 : 0}
      ></canvas>
    {/each}
    <i style:transform={place(middle)} style:opacity={Math.min(1, 4 * middle.near - 2)}></i>
  </div>
</div>

<style>
  .preview {
    --tile: 28rem;
    position: absolute;
    bottom: calc(100% + 2.25rem);
    left: 50%;
    width: 0;
    display: grid;
    justify-items: center;
    gap: 1.5rem;
    color: var(--white);
    pointer-events: none;
    animation: come 350ms var(--ease-calm);
  }

  @keyframes come {
    from {
      opacity: 0;
      transform: translateY(3rem);
    }
  }

  p {
    display: grid;
    justify-items: center;
    gap: 0.25rem;
    margin: 0;
    white-space: nowrap;
    font-size: 1.75rem;
    font-weight: 500;
    color: var(--text-secondary);
  }

  strong {
    font-size: 3.5rem;
    font-weight: 680;
    line-height: 1.1;
    color: var(--white);
  }

  /* as high as the picture under the needle */
  .strip {
    position: relative;
    height: calc(var(--tile) * 0.805);
  }

  .blind .strip {
    display: none;
  }

  canvas,
  i {
    position: absolute;
    bottom: 0;
    left: calc(var(--tile) / -2);
    width: var(--tile);
    aspect-ratio: 16 / 9;
    border-radius: 0.875rem;
    transform-origin: 50% 100%;
  }

  canvas {
    object-fit: cover;
    background: rgb(255 255 255 / 0.12);
    will-change: transform;
  }

  i {
    z-index: 2;
    box-shadow:
      0 0 0 0.2rem var(--white),
      0 1rem 2.5rem rgb(0 0 0 / 0.5);
  }

  @media (max-width: 600px), (max-height: 500px) {
    .preview {
      --tile: 16rem;
      gap: 0.75rem;
    }

    strong {
      font-size: 2.25rem;
    }

    p {
      font-size: 1.4rem;
    }
  }
</style>
