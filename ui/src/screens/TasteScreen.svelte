<script lang="ts">
  import { api } from '../lib/api.ts';
  import { screenRead } from '../lib/focus.ts';
  import { formatRelativeTime } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { ApiTasteEvent, ApiTasteFacet, Lang, ProfileFacet, TasteResponse } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    /** Handed the host's changes count once a mute's recompute has landed. */
    onChanges: (changes: number) => void;
  }

  let { lang, onChanges }: Props = $props();

  let data = $state<TasteResponse | null>(null);
  let loaded = $state(false);

  async function load() {
    try {
      data = await api.taste();
    } catch {
      data = null;
    }
    loaded = true;
  }

  async function contest(leaderId: number, muted: boolean) {
    let moved: number;
    try {
      // the answer comes at once; its ticket is reached when the taste is recomputed
      moved = await api.reach((await api.muteTaste(leaderId, muted)).ticket);
    } catch {
      return;
    }
    onChanges(moved);
    await load();
  }

  // the French name a decade goes by before 2000 is its last two figures ("les années 70")
  const decade = (first: number) => (lang === 'fr' && first >= 1920 && first < 2000 ? String(first % 100).padStart(2, '0') : String(first));

  // what the taste is, then who makes it and what it is about: each line only when there is something to say
  function lines(p: ProfileFacet): string[] {
    const what: string[] = [];
    if (p.genres.length > 0) what.push(p.genres.join(', '));
    if (p.decade_from > 0) {
      what.push(
        p.decade_from === p.decade_to
          ? translate(lang, 'taste.decade', { decade: decade(p.decade_from) })
          : translate(lang, 'taste.decades', { from: decade(p.decade_from), to: decade(p.decade_to) }),
      );
    }
    if (p.tones.length > 0) what.push(p.tones.map((t) => translate(lang, `tone.${t}`)).join(', '));
    const who: string[] = [];
    if (p.directors.length > 0) who.push(translate(lang, 'taste.by', { names: p.directors.join(', ') }));
    if (p.keywords.length > 0) who.push(translate(lang, 'taste.about', { words: p.keywords.join(', ') }));
    return [what, who].filter((l) => l.length > 0).map((l) => l.join('  ·  '));
  }

  // nothing where there is no month-old snapshot to compare against: that is not known, not unchanged
  function shift(f: ApiTasteFacet): { text: string; tone: string } | null {
    if (f.shift === null) return null;
    const points = Math.round(f.shift * 100);
    if (points === 0) return { text: translate(lang, 'taste.unchanged'), tone: 'var(--text-muted)' };
    return points > 0
      ? { text: translate(lang, 'taste.shiftUp', { n: points }), tone: 'var(--text)' }
      : { text: translate(lang, 'taste.shiftDown', { n: -points }), tone: 'var(--error)' };
  }

  const eventKeys: Record<ApiTasteEvent['kind'], string> = {
    finished: 'taste.eventFinished',
    verdict: 'taste.eventVerdict',
    deferred: 'taste.eventDeferred',
    queued: 'taste.eventQueued',
  };

  $effect(() => {
    void load();
  });
</script>

<div class="taste-screen" use:screenRead={!loaded}>
  <header class="section-head">
    <h1 class="t-display">{translate(lang, 'taste.title')}</h1>
    <span>{translate(lang, 'taste.head')}</span>
  </header>

  {#if loaded && (data?.facets.length ?? 0) === 0}
    <p class="empty">{translate(lang, 'taste.empty')}</p>
  {:else if data}
    <div class="columns">
      <div class="facets">
        {#each data.facets as facet (facet.leader_id)}
          {@const profile = data.profile.facets.find((p) => p.leader_id === facet.leader_id)}
          {@const moved = facet.muted ? { text: translate(lang, 'taste.muted'), tone: 'var(--text-muted)' } : shift(facet)}
          <section class="facet">
            <div class="facet-head">
              <h2 class="t-title">{translate(lang, 'taste.ledBy', { title: facet.leader })}</h2>
              {#if moved}<span class="shift" style:color={moved.tone}>{moved.text}</span>{/if}
              <button type="button" class="btn btn-fit" onclick={() => contest(facet.leader_id, !facet.muted)}>
                {translate(lang, facet.muted ? 'taste.unmute' : 'taste.less')}
              </button>
            </div>
            <div class="bar"><div class="fill" style:width={`${Math.min(Math.max(facet.weight, 0), 1) * 100}%`}></div></div>
            {#if profile}
              {#each lines(profile) as line (line)}<p class="line">{line}</p>{/each}
            {/if}
          </section>
        {/each}
        {#if data.profile.avoid.length > 0}
          <p class="avoid">{translate(lang, 'taste.avoid', { genres: data.profile.avoid.join(', ') })}</p>
        {/if}
      </div>
      <section class="ledger">
        <h2 class="t-label">{translate(lang, 'taste.ledger')}</h2>
        {#each data.ledger as ev, i (`${ev.at}-${i}`)}
          <!-- a log longer than the screen is read by moving down it -->
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <div class="entry" tabindex="0">
            <span class="when t-label">{formatRelativeTime(ev.at, lang)}</span>
            <span class="what">{translate(lang, eventKeys[ev.kind], { title: ev.title })}</span>
          </div>
        {:else}
          <p class="quiet">{translate(lang, 'taste.empty')}</p>
        {/each}
      </section>
    </div>
  {/if}

  <p class="note">{translate(lang, 'taste.note')}</p>
</div>

<style>
  .taste-screen {
    min-height: 100vh;
    padding: var(--s64) var(--gutter) var(--overscan);
    display: flex;
    flex-direction: column;
  }

  .shift,
  .avoid,
  .quiet,
  .note,
  .empty {
    color: var(--text-muted);
  }

  .shift {
    white-space: nowrap;
  }

  .columns {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 38rem;
    align-items: start;
    gap: var(--s64) var(--s104);
    padding: var(--s64) 0;
  }

  .facets {
    display: flex;
    flex-direction: column;
    gap: var(--s40);
  }

  .facet-head {
    display: flex;
    align-items: baseline;
    gap: var(--s16) var(--s24);
  }

  .facet-head h2 {
    margin: 0;
    flex: 1;
    min-width: 0;
    color: var(--text);
  }

  .bar {
    height: 0.375rem;
    margin-top: var(--s16);
    border-radius: var(--radius-pill);
    background: var(--glass-control);
  }

  .fill {
    height: 100%;
    border-radius: inherit;
    background: var(--text-secondary);
  }

  /* the double spaces around a separator are kept */
  .line {
    margin: var(--s16) 0 0;
    color: var(--text-secondary);
    line-height: 1.35;
    white-space: pre-wrap;
  }

  .line + .line {
    margin-top: var(--s8);
  }

  .avoid,
  .quiet,
  .note,
  .empty {
    margin: 0;
    line-height: 1.35;
  }

  .ledger h2 {
    margin: 0 0 var(--s8);
  }

  .entry {
    display: grid;
    grid-template-columns: 12rem minmax(0, 1fr);
    align-items: baseline;
    gap: var(--s16);
    margin: 0 calc(-1 * var(--s16));
    padding: var(--s16);
    box-shadow: inset 0 -1px 0 var(--glass-rule);
    color: var(--text-secondary);
    outline: none;
  }

  .entry:focus-visible {
    border-radius: var(--radius-badge);
    background: var(--lit);
    color: var(--on-white);
  }

  .entry:focus-visible .when {
    color: inherit;
  }

  .empty {
    font-size: var(--type-body);
    padding-top: var(--s64);
  }

  .note {
    margin-top: auto;
    max-width: 73.75rem;
  }

  /* the title stands beside the round Back a finger or a pointer is given, on its middle */
  @media (any-pointer: fine), (any-pointer: coarse) {
    .taste-screen {
      padding-top: calc(var(--pill-top) + 1.625rem - 0.51 * var(--type-display));
    }

    .section-head {
      padding-left: 6rem;
    }
  }

  @media (max-width: 900px) {
    .columns {
      grid-template-columns: minmax(0, 1fr);
      padding: var(--s40) 0;
    }

    .facet-head .btn {
      min-height: 4.4rem;
      padding-block: 0;
    }
  }

  @media (max-width: 600px) {
    .section-head {
      flex-direction: column;
      align-items: flex-start;
      gap: 0;
    }

    .section-head span {
      white-space: normal;
    }

    .facet-head {
      flex-wrap: wrap;
      justify-content: space-between;
    }

    .facet-head h2 {
      flex-basis: 100%;
    }

    .entry {
      grid-template-columns: 11.5rem minmax(0, 1fr);
    }
  }
</style>
