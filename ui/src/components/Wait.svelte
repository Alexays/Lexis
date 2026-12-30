<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Lang } from '../lib/types.ts';
  import Ring from './Ring.svelte';

  let { lang }: { lang: Lang } = $props();
</script>

<!-- over the middle of a film that does not come, once that lasts -->
<Ring {lang} after={1500} />
<p class="goes-on">{translate(lang, 'common.goesOn')}</p>

<style>
  /* a promise with a condition: a server away is waited for without limit, one that only fails for a minute */
  .goes-on {
    position: absolute;
    top: calc(50% + 4.5rem);
    left: 0;
    right: 0;
    margin: 0;
    padding: 0 var(--gutter);
    font-size: var(--type-body);
    font-weight: 600;
    text-align: center;
    color: var(--white);
    text-shadow: 0 0 0.375rem rgb(0 0 0 / 0.95), 0 0 2px rgb(0 0 0 / 0.98);
    pointer-events: none;
    animation: appear var(--dur-overlay-out) 10s backwards;
  }
</style>
