<script lang="ts">
  import { api } from '../lib/api.ts';
  import { screenRead } from '../lib/focus.ts';
  import { formatRelativeTime } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { ApiTasteEvent, ApiTasteFacet, Lang, ProfileFacet, TasteResponse } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    /** Handed the host's changes count a mute moved, then the one its recompute moved. */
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
      moved = (await api.muteTaste(leaderId, muted)).changes;
    } catch {
      return;
    }
    onChanges(moved);
    // the rows the taste deals are recomputed behind the answer
    void api.changes(moved).then((r) => onChanges(r.changes), () => {});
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
      ? { text: translate(lang, 'taste.shiftUp', { n: points }), tone: 'var(--accent)' }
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
  <header class="head">
    <h1 class="t-display">{translate(lang, 'taste.title')}</h1>
    <span class="trailing">{translate(lang, 'taste.head')}</span>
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
          <div class="entry">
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
  /* the two columns (1080 + 104 + 640) are wider than the screen less two gutters: tvOS centres the overflow,
     which leaves 48 points each side */
  .taste-screen {
    min-height: 100vh;
    padding: var(--s64) 48px var(--s40);
    display: flex;
    flex-direction: column;
  }

  /* the taller line box SwiftUI gives the display face, then the rule under the head */
  .head {
    padding: 10px 0 var(--s16);
    border-bottom: 1px solid var(--hairline);
    display: flex;
    align-items: last baseline;
    justify-content: space-between;
    gap: var(--s24);
  }

  .head h1 {
    margin: 0;
    padding-bottom: 11px;
    text-transform: uppercase;
    white-space: nowrap;
  }

  .trailing,
  .shift,
  .avoid,
  .quiet,
  .note,
  .empty {
    color: var(--text-muted);
  }

  .trailing,
  .shift {
    white-space: nowrap;
  }

  .columns {
    display: flex;
    align-items: flex-start;
    gap: var(--s104);
    padding-top: var(--s64);
  }

  .facets {
    width: 1080px;
    display: flex;
    flex-direction: column;
    gap: var(--s40);
  }

  .facet-head {
    display: flex;
    align-items: baseline;
    gap: var(--s24);
  }

  .facet-head h2 {
    margin: 0;
    flex: 1;
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* a plain label in the filled control: no frame of its own under the padding */

  .bar {
    height: 8px;
    margin-top: var(--s16);
    border-radius: var(--radius-pill);
    background: var(--glass-control);
  }

  .fill {
    height: 100%;
    border-radius: inherit;
    background: var(--accent);
  }

  .line {
    margin: var(--s8) 0 0;
    color: var(--text-secondary);
    white-space: pre;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .avoid,
  .quiet,
  .note,
  .empty {
    margin: 0;
  }

  .ledger {
    width: 640px;
  }

  .ledger h2 {
    margin: 0 0 var(--s24);
  }

  .entry {
    display: flex;
    align-items: flex-start;
    gap: var(--s24);
    padding: var(--s16) 0;
    border-bottom: 1px solid var(--glass-rule);
  }

  .when {
    flex: none;
    width: 280px;
  }

  .what {
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }

  .empty {
    font-size: var(--type-body);
    padding-top: var(--s64);
  }

  .note {
    margin-top: auto;
    max-width: 1180px;
  }
</style>
