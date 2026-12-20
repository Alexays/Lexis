<script lang="ts">
  import { api } from '../lib/api.ts';
  import { translate } from '../lib/i18n.ts';
  import type { Lang, LaunchSurface, PersonDetail, TitleItem } from '../lib/types.ts';
  import PosterRow from '../components/PosterRow.svelte';

  interface Props {
    lang: Lang;
    personId?: number;
    personName: string;
    onOpenTitle: (titleId: number, surface?: LaunchSurface) => void;
    onBack: () => void;
  }

  let { lang, personId, personName, onOpenTitle, onBack }: Props = $props();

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

<div class="person-screen">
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
        {#if total === 0}
          <!-- the page has no rail to land on: the remote needs somewhere -->
          <!-- svelte-ignore a11y_autofocus -->
          <button type="button" class="btn back" autofocus onclick={onBack}>{translate(lang, 'common.back')}</button>
        {/if}
      {/if}
    </div>
  </header>

  {#each rails as rail (rail.title)}
    <PosterRow title={rail.title} items={rail.items} poster {lang} onOpen={(it) => onOpenTitle(it.id, { surface: 'person' })} />
  {/each}
</div>

<style>
  /* tvOS's PersonScreen: the face and the words beside it, then the rails */
  .person-screen {
    padding: var(--s104) 0 var(--s64);
  }

  .person-head {
    max-width: 1200px;
    padding: 0 var(--gutter) var(--s40);
    display: flex;
    align-items: flex-start;
    gap: var(--s40);
  }

  .disc {
    position: relative;
    flex: none;
    width: 160px;
    height: 160px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    overflow: hidden;
    background: var(--bg-2);
    box-shadow: var(--shadow-rest);
  }

  .disc img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .initials {
    font-size: 44px;
    font-weight: 600;
    letter-spacing: 1px;
    color: var(--text-secondary);
  }

  h1 {
    margin: 0;
    max-width: var(--measure);
  }

  .jobs,
  .count {
    margin: var(--s16) 0 0;
    font-size: var(--type-caption);
    white-space: pre;
  }

  .jobs {
    font-weight: 600;
    color: var(--text);
  }

  .count {
    color: var(--text-secondary);
  }

  .back {
    margin-top: var(--s24);
  }
</style>
