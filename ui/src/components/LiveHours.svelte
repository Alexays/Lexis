<script lang="ts">
  import { clock } from '../lib/liveWords.ts';
  import type { Lang, Programme } from '../lib/types.ts';
  import { gone } from './LivePicture.svelte';

  let { lang, programme, now }: { lang: Lang; programme: Programme; now: number } = $props();
</script>

<!-- when it starts, how far it is and when it ends -->
<span class="hours t-tabular">
  {clock(lang, programme.start)}
  <span class="bar"><span style:width={`${gone(programme, now)}%`}></span></span>
  {clock(lang, programme.stop)}
</span>

<style>
  .hours {
    display: flex;
    align-items: center;
    gap: var(--s16);
    white-space: nowrap;
  }

  .bar {
    flex: 1;
    height: 0.4375rem;
    border-radius: 0.25rem;
    background: rgb(255 255 255 / 0.3);
    overflow: hidden;
  }

  .bar span {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--white);
  }
</style>
