<script lang="ts">
  import { api } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang, LaunchSurface, PersonDetail } from '../lib/types.ts';
  import PosterRow from '../components/PosterRow.svelte';

  interface Props {
    lang: Lang;
    personId?: number;
    personName: string;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
  }

  let { lang, personId, personName, onOpenTitle }: Props = $props();

  let person = $state<PersonDetail | null>(null);
  let loading = $state(true);

  $effect(() => {
    const id = personId;
    const name = personName;
    loading = true;
    void api
      .person(id, name)
      .then((res) => {
        person = res;
      })
      .catch(() => {
        person = null;
      })
      .finally(() => {
        loading = false;
      });
  });

  let totalCredits = $derived.by(() => {
    if (!person) return 0;
    const ids = new Set<number>();
    for (const list of [person.acted_in, person.directed, person.wrote, person.scored]) {
      for (const item of list) ids.add(item.id);
    }
    return ids.size;
  });
</script>

<div class="person-screen">
  <header class="person-head">
    {#if person}
      <div class="avatar">
        <img
          src={api.artworkUrl('face', person.person_id)}
          alt={person.name}
          onerror={(e) => {
            (e.currentTarget as HTMLImageElement).style.display = 'none';
          }}
        />
        <span aria-hidden="true">{person.name.slice(0, 1).toUpperCase()}</span>
      </div>
    {/if}
    <div>
      <h1 class="t-title">{person?.name ?? personName}</h1>
      {#if !loading}
        <p class="sub t-tabular">
          {totalCredits > 0
            ? translate(lang, 'person.inLibrary', { count: totalCredits })
            : translate(lang, 'person.nothingHere')}
        </p>
      {/if}
    </div>
  </header>

  {#if loading}
    <p class="t-label pad">{translate(lang, 'common.loading')}</p>
  {:else if person}
    <div class="rails">
      {#if person.directed.length > 0}
        <PosterRow
          title={translate(lang, 'person.directing')}
          items={person.directed}
          {lang}
          onOpen={(it) => onOpenTitle(it.id, { surface: 'person' })}
        />
      {/if}
      {#if person.acted_in.length > 0}
        <PosterRow
          title={translate(lang, 'person.acting')}
          items={person.acted_in}
          {lang}
          onOpen={(it) => onOpenTitle(it.id, { surface: 'person' })}
        />
      {/if}
      {#if person.wrote.length > 0}
        <PosterRow
          title={translate(lang, 'person.writing')}
          items={person.wrote}
          {lang}
          onOpen={(it) => onOpenTitle(it.id, { surface: 'person' })}
        />
      {/if}
      {#if person.scored.length > 0}
        <PosterRow
          title={translate(lang, 'person.music')}
          items={person.scored}
          {lang}
          onOpen={(it) => onOpenTitle(it.id, { surface: 'person' })}
        />
      {/if}
    </div>
  {/if}
</div>

<style>
  .person-screen {
    padding: calc(var(--nav-height) + var(--s24)) 0 var(--s64);
    display: flex;
    flex-direction: column;
    gap: var(--s40);
  }

  .person-head {
    padding: 0 var(--gutter);
    display: flex;
    align-items: center;
    gap: var(--s24);
  }

  .person-head h1 {
    margin: 0;
  }

  .sub {
    margin: 6px 0 0;
    color: var(--text-secondary);
  }

  .avatar {
    position: relative;
    width: 84px;
    height: 84px;
    border-radius: 50%;
    overflow: hidden;
    background: linear-gradient(155deg, #242136, var(--bg-2));
    border: 1px solid var(--glass-rule);
    display: grid;
    place-items: center;
    font-size: 28px;
    font-weight: 700;
    color: var(--text-muted);
  }

  .avatar img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .pad {
    padding: 0 var(--gutter);
  }

  .rails {
    display: flex;
    flex-direction: column;
    gap: var(--s24);
  }
</style>
