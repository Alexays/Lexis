import { api } from './api.ts';
import type { QueueItem } from './types.ts';

/** The titles part way through and those with an episode next: each carries its bar wherever it is shown. */
class Queue {
  items = $state.raw<QueueItem[]>([]);
  of = $derived(new Map(this.items.map((q) => [q.item.id, q])));

  read(): void {
    void api.queue().then((r) => (this.items = r.queue), () => {});
  }
}

export const queue = new Queue();
