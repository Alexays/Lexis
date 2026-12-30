<script lang="ts">
  import { translate } from '../lib/i18n.ts';
  import { clock, say } from '../lib/liveWords.ts';
  import type { Channel, Lang, LiveFound, Programme } from '../lib/types.ts';
  import LivePicture from './LivePicture.svelte';

  let { lang, found, onPick }: { lang: Lang; found: LiveFound; onPick: (channel: Channel, to?: Programme) => void } = $props();

  // the time as the words were answered, then as the remote comes back to them
  let now = $derived(found && Date.now() / 1000);
  // the titles stand under these: more of them on a press
  const FEW: number = 4;
  let most = $derived(found && FEW);

  const EVENING = 18;
  function when({ start }: Programme): string {
    if (start <= now) return say(lang, 'live.onAir');
    // nothing is found further than a day ahead
    const at = new Date(start * 1000);
    const day = at.getDate() !== new Date(now * 1000).getDate() ? 'tomorrow' : at.getHours() < EVENING ? 'today' : 'tonight';
    return say(lang, `live.at.${day}`, { time: clock(lang, start) });
  }
</script>

{#snippet more(count: number)}
  {#if count > most}
    <button type="button" class="chip" onclick={() => (most = Infinity)}>{translate(lang, 'row.more')}</button>
  {/if}
{/snippet}

<div class="hits" onfocusin={() => (now = Date.now() / 1000)}>
  {#if found.programmes.length}
    <section data-focus-section>
      <h2 class="t-row-title">{say(lang, 'live.soon')}</h2>
      <div class="programmes">
        {#each found.programmes.slice(0, most) as { channel, programme } (`${channel.id} ${programme.start}`)}
          <button type="button" class="card" onclick={() => onPick(channel, programme.start * 1000 > Date.now() ? programme : undefined)}>
            <span class="leans"><LivePicture {channel} {programme} now={programme.start <= now ? now : undefined} /></span>
            <span class="words">
              <small>{[channel.name, programme.genre && say(lang, `live.kind.${programme.genre}`)].filter(Boolean).join(' · ')}</small>
              <strong>{programme.title}</strong>
              <small class="when">{when(programme)}</small>
            </span>
          </button>
        {/each}
        {@render more(found.programmes.length)}
      </div>
    </section>
  {/if}
  {#if found.channels.length}
    <section data-focus-section>
      <h2 class="t-row-title">{say(lang, 'live.channels')}</h2>
      <div class="channels">
        {#each found.channels.slice(0, most) as channel (channel.id)}
          <button type="button" class="card" onclick={() => onPick(channel)}>
            <span class="leans"><LivePicture {channel} programme={null} /></span>
            <span class="name">{channel.name}</span>
          </button>
        {/each}
        {@render more(found.channels.length)}
      </div>
    </section>
  {/if}
</div>

<style>
  .hits {
    --disc: 3.5rem;
    display: flex;
    gap: 6rem;
    margin-bottom: var(--s64);
  }

  section {
    flex: 1;
    min-width: 0;
  }

  h2 {
    margin: 0 0 var(--s24);
  }

  .programmes,
  .channels {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(40rem, 100%), 1fr));
    gap: 2rem;
  }

  .channels {
    grid-template-columns: repeat(auto-fill, minmax(18rem, 1fr));
    gap: 1.75rem;
  }

  .card {
    min-width: 0;
    outline: none;
    text-align: left;
  }

  .programmes .card {
    display: flex;
    align-items: center;
    gap: 1.75rem;
  }

  .leans {
    display: block;
  }

  .programmes .leans {
    flex: none;
    width: 19.5rem;
  }

  .channels :global(.picture) {
    aspect-ratio: 2;
  }

  .chip {
    justify-self: start;
    align-self: start;
  }

  .words {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  small,
  strong,
  .name {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  small {
    font-size: var(--type-caption);
    color: var(--text-secondary);
  }

  .when {
    color: var(--white);
  }

  strong {
    font-size: 1.75rem;
    font-weight: 600;
    letter-spacing: -0.018em;
  }

  .name {
    display: block;
    margin-top: 0.875rem;
    font-size: var(--type-body);
    font-weight: 500;
  }

  @media (max-width: 900px) {
    .hits {
      flex-direction: column;
      gap: var(--s40);
    }
  }

  @media (max-width: 600px) {
    .programmes .leans {
      width: 15rem;
    }

    .channels {
      grid-template-columns: 1fr 1fr;
    }
  }
</style>
