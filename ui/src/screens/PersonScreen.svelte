<script lang="ts">
  import { api } from '../lib/api.ts';
  import { screenRead } from '../lib/focus.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang, LaunchSurface, PersonDetail, TitleItem } from '../lib/types.ts';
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

  let name = $derived(person?.name ?? personName);
  let jobs = $derived(
    person
      ? (
          [
            ['person.acting', person.acted_in],
            ['person.directing', person.directed],
            ['person.writing', person.wrote],
            ['person.music', person.scored],
          ] as const
        ).filter(([, items]) => items.length > 0)
      : [],
  );
  // a film they directed and acted in is one film in the library
  let total = $derived(new Set(jobs.flatMap(([, items]) => items.map((i) => i.id))).size);
  // One rail per job with a shelf's worth of titles; the jobs with fewer share one rail named after all of
  // them, holding only what the rails above do not show: a rail of one poster is not a row.
  let rails = $derived.by(() => {
    const full = jobs.filter(([, items]) => items.length >= 3);
    const out = full.map(([key, items]) => ({ title: `${translate(lang, key)}  ·  ${items.length}`, items }));
    const shown = new Set(full.flatMap(([, items]) => items.map((i) => i.id)));
    const rest: TitleItem[] = [];
    const restJobs: string[] = [];
    for (const [key, items] of jobs) {
      if (items.length >= 3) continue;
      const before = rest.length;
      for (const i of items) {
        if (shown.has(i.id)) continue;
        shown.add(i.id);
        rest.push(i);
      }
      if (rest.length > before) restJobs.push(translate(lang, key));
    }
    if (rest.length > 0) out.push({ title: restJobs.join('  ·  '), items: rest });
    return out;
  });
</script>

<div class="person-screen" use:screenRead={loading}>
  <header class="person-head">
    <span class="disc">
      <span class="initials">{name.split(/\s+/).slice(0, 2).map((w) => w[0]).join('').toUpperCase()}</span>
      {#if person?.person_id}
        <img src={api.artworkUrl('face', person.person_id)} alt="" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.display = 'none')} />
      {/if}
    </span>
    <div class="words">
      <h1 class="t-display">{name}</h1>
      {#if !loading}
        {#if jobs.length > 0}
          <p class="jobs">{jobs.map(([key]) => translate(lang, key)).join('  ·  ')}</p>
        {/if}
        <p class="count t-tabular">
          {total > 0 ? translate(lang, 'person.inLibrary', { count: total }) : translate(lang, 'person.nothingHere')}
        </p>
      {/if}
    </div>
  </header>

  <div class="rails">
    {#each rails as rail (rail.title)}
      <PosterRow title={rail.title} items={rail.items} {lang} onOpen={(it) => onOpenTitle(it.id, { surface: 'person' })} />
    {/each}
  </div>
</div>

<style>
  .person-screen {
    padding: calc(var(--nav-height) + var(--s40)) 0 var(--s64);
  }

  .person-head {
    padding: 0 var(--gutter) var(--s64);
    display: flex;
    align-items: center;
    gap: var(--s40);
  }

  .disc {
    position: relative;
    flex: none;
    width: 10rem;
    height: 10rem;
    display: grid;
    place-items: center;
    border-radius: 50%;
    overflow: hidden;
    background: var(--bg-2);
    box-shadow: var(--shadow-rest), 0 0 0 1px var(--glass-rule);
  }

  .disc img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .initials {
    font-size: 2.75rem;
    font-weight: 600;
    color: var(--text-secondary);
  }

  h1 {
    margin: 0;
    max-width: var(--measure);
  }

  .jobs,
  .count {
    margin: var(--s16) 0 0;
    font-size: var(--type-body);
    white-space: pre-wrap;
  }

  .jobs {
    font-weight: 550;
    color: var(--text);
  }

  .count {
    margin-top: var(--s8);
    color: var(--text-muted);
  }

  .rails {
    display: flex;
    flex-direction: column;
    gap: var(--s16);
  }

  @media (max-width: 600px) {
    .person-screen {
      padding: var(--s64) 0 10rem;
    }

    .person-head {
      flex-direction: column;
      gap: var(--s24);
      padding-bottom: var(--s40);
      text-align: center;
    }
  }
</style>
