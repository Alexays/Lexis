<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import type { Lang } from '../lib/types.ts';

  let { lang }: { lang: Lang } = $props();
</script>

<!-- over the middle of a film that does not come, once that lasts -->
<div class="wait" role="status" aria-label={translate(lang, 'common.loading')}></div>
<p class="goes-on">{translate(lang, 'common.goesOn')}</p>

<style>
  .wait {
    position: absolute;
    top: calc(50% - 2.5rem);
    left: calc(50% - 2.5rem);
    width: 5rem;
    height: 5rem;
    border: 0.375rem solid rgb(255 255 255 / 0.25);
    border-top-color: var(--white);
    border-radius: 50%;
    box-shadow: 0 0 1.5rem rgb(0 0 0 / 0.35), inset 0 0 1.5rem rgb(0 0 0 / 0.35);
    pointer-events: none;
    animation: appear 400ms 1.5s backwards, turn 1s 1.5s linear infinite;
  }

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

  @keyframes turn {
    to {
      transform: rotate(1turn);
    }
  }
</style>
