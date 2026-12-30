/** Its entrance (the style of `.enters`) plays as it is made, and not again each time its screen comes back. */
export function enters(el: HTMLElement): void {
  el.classList.add('enters');
  el.addEventListener('animationend', function end(e) {
    // what is in it has entrances of its own
    if (e.target !== el) return;
    el.classList.remove('enters');
    el.removeEventListener('animationend', end);
  });
}
