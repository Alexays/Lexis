/** How long the speed of a finger is averaged over, in seconds: one event alone says too little. */
const SMOOTH = 0.05;
/** How long a lifted finger would go on at its speed to go as far as the film coasts, in seconds. */
const COAST = 0.35;
/** How long a coast lasts, in ms: eased out by its cube, it starts at the very speed of the finger. */
export const COAST_MS = 3 * COAST * 1000;

/** A finger sliding along a film: slow it goes by the second, quick by the minute, the same in a film of any length. */
export function swipe() {
  // widths of the screen, then seconds of film, gone each second
  let speed = 0;
  let rate = 0;
  return {
    /** The seconds of film that `by` pixels are worth, `ms` after the last ones. */
    move(by: number, ms: number): number {
      const secs = Math.max(4, ms) / 1000;
      const way = by / window.innerWidth;
      const share = Math.min(1, secs / SMOOTH);
      speed += (Math.abs(way) / secs - speed) * share;
      const gone = way * Math.min(480, 20 + 70 * speed ** 1.35);
      rate += (gone / secs - rate) * share;
      return gone;
    },
    /** The seconds of film the finger leaves to go, lifted `ms` after its last move. */
    lift: (ms: number): number => (ms > 60 ? 0 : rate * COAST),
  };
}
