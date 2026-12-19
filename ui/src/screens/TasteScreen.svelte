<script lang="ts">
  import { api } from '../lib/api.ts';
  import { formatRelativeTime } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { ApiTasteEvent, Lang, TasteResponse } from '../lib/types.ts';

  interface Props {
    lang: Lang;
    onOpenTitle: (titleId: number) => void;
  }

  let { lang, onOpenTitle }: Props = $props();

  let data = $state<TasteResponse | null>(null);
  let loading = $state(true);

  async function loadTaste() {
    loading = true;
    try {
      data = await api.taste();
    } catch {
      data = null;
    } finally {
      loading = false;
    }
  }

  async function toggleMute(leaderId: number, currentlyMuted: boolean) {
    try {
      await api.muteTaste(leaderId, !currentlyMuted);
      await loadTaste();
    } catch {
      // Ignore
    }
  }

  function eventText(ev: ApiTasteEvent): string {
    const key =
      ev.kind === 'finished'
        ? 'taste.eventFinished'
        : ev.kind === 'verdict'
          ? 'taste.eventVerdict'
          : ev.kind === 'deferred'
            ? 'taste.eventDeferred'
            : 'taste.eventQueued';
    return translate(lang, key, { title: ev.title });
  }

  $effect(() => {
    void loadTaste();
  });
</script>

<div class="taste-screen">
  <header class="head">
    <span class="t-label">{translate(lang, 'taste.head')}</span>
    <h1 class="t-title">{translate(lang, 'taste.title')}</h1>
    <p class="note">{translate(lang, 'taste.note')}</p>
  </header>

  {#if loading}
    <p class="t-label">{translate(lang, 'common.loading')}</p>
  {:else if !data || (data.profile.facets.length === 0 && data.facets.length === 0 && data.ledger.length === 0)}
    <div class="empty glass-panel">
      <p>{translate(lang, 'taste.empty')}</p>
    </div>
  {:else}
    {#if data.profile.facets.length > 0 || data.facets.length > 0}
      <div class="facets-grid">
        {#each data.facets as facet (facet.leader_id)}
          {@const profile = data.profile.facets.find((p) => p.leader_id === facet.leader_id)}
          {@const pct = Math.round((profile?.share ?? facet.weight) * 100)}
          <article class="facet-card glass-panel" class:muted={facet.muted}>
            <div class="facet-top">
              <div>
                <span class="t-label">
                  {translate(lang, 'taste.ledBy', { title: facet.leader })}
                </span>
                <button
                  type="button"
                  class="leader-link t-headline"
                  onclick={() => onOpenTitle(facet.leader_id)}
                >
                  {facet.leader}
                </button>
              </div>
              <span class="share t-tabular">{pct}%</span>
            </div>

            <div class="bar-track">
              <div class="bar-fill" style:width={`${Math.max(6, Math.min(100, pct))}%`}></div>
            </div>

            {#if profile}
              <div class="facet-details">
                {#if profile.genres.length > 0}
                  <div class="tag-row">
                    {#each profile.genres.slice(0, 4) as g (g)}
                      <span class="tag">{g}</span>
                    {/each}
                  </div>
                {/if}
                {#if profile.directors.length > 0}
                  <p class="sub">{profile.directors.slice(0, 3).join(', ')}</p>
                {/if}
                {#if profile.decade_from > 0}
                  <p class="sub t-tabular">
                    {profile.decade_from === profile.decade_to
                      ? `${profile.decade_from}s`
                      : `${profile.decade_from}s – ${profile.decade_to}s`}
                  </p>
                {/if}
              </div>
            {/if}

            <div class="facet-foot">
              {#if facet.shift !== null && Math.abs(facet.shift) >= 0.01}
                <span class="shift t-tabular">
                  {facet.shift > 0
                    ? translate(lang, 'taste.shiftUp', { n: Math.round(facet.shift * 100) })
                    : translate(lang, 'taste.shiftDown', { n: Math.round(Math.abs(facet.shift) * 100) })}
                </span>
              {:else}
                <span></span>
              {/if}

              <button
                type="button"
                class="chip"
                class:active={facet.muted}
                onclick={() => toggleMute(facet.leader_id, facet.muted)}
              >
                {facet.muted ? translate(lang, 'taste.unmute') : translate(lang, 'taste.less')}
              </button>
            </div>
          </article>
        {/each}
      </div>
    {/if}

    {#if data.profile.avoid.length > 0}
      <div class="avoid-bar glass-panel">
        {translate(lang, 'taste.avoid', { genres: data.profile.avoid.join(', ') })}
      </div>
    {/if}

    {#if data.ledger.length > 0}
      <section class="ledger">
        <h2 class="t-label">{translate(lang, 'taste.ledger')}</h2>
        <div class="ledger-list glass-panel">
          {#each data.ledger as ev, i (`${ev.at}-${i}`)}
            <div class="ledger-row">
              <span>{eventText(ev)}</span>
              <span class="when t-tabular">{formatRelativeTime(ev.at, lang)}</span>
            </div>
          {/each}
        </div>
      </section>
    {/if}
  {/if}
</div>

<style>
  .taste-screen {
    padding: calc(var(--nav-height) + var(--s24)) var(--gutter) var(--s64);
    display: flex;
    flex-direction: column;
    gap: var(--s24);
    max-width: 1120px;
  }

  .head h1 {
    margin: 4px 0 10px;
  }

  .note {
    margin: 0;
    max-width: 680px;
    color: var(--text-secondary);
  }

  .facets-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(290px, 1fr));
    gap: var(--s16);
  }

  .facet-card {
    padding: 20px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .facet-card.muted {
    opacity: 0.62;
  }

  .facet-top {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
  }

  .leader-link {
    display: block;
    margin-top: 4px;
    text-align: left;
  }

  .leader-link:hover,
  .leader-link:focus-visible {
    outline: none;
    color: var(--accent);
  }

  .share {
    font-size: 20px;
    font-weight: 700;
    color: var(--accent);
  }

  .bar-track {
    height: 6px;
    border-radius: var(--radius-pill);
    background: var(--glass-control);
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    border-radius: var(--radius-pill);
    background: var(--accent);
  }

  .facet-details {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .tag-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .tag {
    padding: 3px 9px;
    border-radius: var(--radius-badge);
    background: var(--glass-control);
    font-size: 12px;
    color: var(--text-secondary);
  }

  .sub {
    margin: 0;
    font-size: 13px;
    color: var(--text-muted);
  }

  .facet-foot {
    margin-top: auto;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .shift {
    font-size: 12px;
    color: var(--text-muted);
  }

  .avoid-bar {
    padding: 16px 20px;
    color: var(--text-secondary);
  }

  .ledger {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .ledger h2 {
    margin: 0;
  }

  .ledger-list {
    overflow: hidden;
  }

  .ledger-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 13px 18px;
    border-bottom: 1px solid var(--glass-rule);
    font-size: 14px;
  }

  .ledger-row:last-child {
    border-bottom: none;
  }

  .when {
    font-size: 12.5px;
    color: var(--text-muted);
    white-space: nowrap;
  }

  .empty {
    padding: var(--s40);
    text-align: center;
    color: var(--text-secondary);
  }
</style>
