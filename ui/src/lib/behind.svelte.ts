/** What a screen asks to have behind it: a title's picture, stepped back (`dim`) or out of focus (`soft`). */
export class Behind {
  titleId = $state<number | null>(null);
  dim = $state(false);
  soft = $state(false);
}
