/** Its entrance (the style of `.enters`) plays as it is made, and not again each time its screen comes back. */
export function enters(el: HTMLElement): void {
  el.classList.add('enters');
  el.addEventListener('animationend', () => el.classList.remove('enters'), { once: true });
}
