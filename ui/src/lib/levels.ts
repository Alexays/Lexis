import { api, type ApiError } from './api.ts';

export type Level = 'light' | 'sound';

/** How far a finger moves on the picture before it slides rather than taps. */
export const SLIDES = 12;
/** The share of the picture's height that goes from none to all of the sound, or of the light. */
const REACH = 0.6;

/** What a finger come down at `x` slides: across, or up and down the light on the left and the sound on the right. */
export function slideOf(x: number, dx: number, dy: number): 'across' | Level | null {
  if (Math.hypot(dx, dy) < SLIDES) return null;
  if (Math.abs(dx) > Math.abs(dy)) return 'across';
  return x < window.innerWidth / 2 ? 'light' : 'sound';
}

/**
 * Turns the light and the sound of the system, or the sound of `video` itself on a host that sets none, and has each
 * level shown.
 */
export function levels(video: () => HTMLVideoElement | null | undefined, show: (way: Level, level: number) => void) {
  // how far each is yet to turn while the host still sets the last step
  const turns = { light: { by: 0, busy: false }, sound: { by: 0, busy: false } };
  let lit = false;
  let ownSound = false;
  let muted = false;
  let volume = 1;

  /** Gives the video the sound the viewer has set. */
  function give() {
    const v = video();
    if (v) Object.assign(v, { volume, muted });
  }

  async function turn(way: Level, by: number) {
    if (way === 'sound' && ownSound) return turnVideo(by);
    const step = turns[way];
    step.by += by;
    if (step.busy) return;
    step.busy = true;
    try {
      do {
        const asked = step.by;
        const { level } = await (way === 'light' ? api.brightness(asked) : api.volume(asked));
        step.by -= asked;
        if (way === 'light') lit = true;
        else if (level > 0) {
          muted = false;
          give();
        }
        show(way, level);
      } while (step.by !== 0);
    } catch (error) {
      if (way === 'sound' && (error as ApiError).status === 404) {
        ownSound = true;
        turnVideo(step.by);
      }
      step.by = 0;
    }
    step.busy = false;
  }

  function turnVideo(by: number) {
    volume = Math.max(0, Math.min(1, (muted ? 0 : volume) + by));
    muted = volume === 0;
    give();
    show('sound', volume);
  }

  return {
    give,
    turn,
    /** Follows a finger gone `dy` points down the picture. */
    slide: (way: Level, dy: number) => void turn(way, -dy / (window.innerHeight * REACH)),
    mute() {
      muted = !muted;
      give();
      if (muted) show('sound', 0);
      else void turn('sound', 0);
    },
    /** Gives the screen the viewer's own light back. */
    leave: () => lit && void api.ownBrightness().catch(() => {}),
  };
}
