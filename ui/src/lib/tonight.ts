import { api } from './api.ts';
import type { TonightTrio } from './types.ts';

// The refusals this evening has left, as the host said last: with none it sets nothing aside, and answers the same.
let left = Infinity;

export function heard(trio: TonightTrio | null): void {
  left = trio?.passes_left ?? Infinity;
}

/** Sets a title aside for tonight: what is dealt then, and whether the host did it. */
export async function defer(titleId: number): Promise<{ trio: TonightTrio | null; done: boolean }> {
  const before = left;
  const { trio } = await api.deferTonight(titleId);
  heard(trio);
  return { trio, done: before > 0 || left > 0 };
}
