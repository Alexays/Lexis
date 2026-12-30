<script lang="ts">
  import { tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { formatEpisodeCode } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { ApiVerdict, DetailResponse, Lang } from '../lib/types.ts';
  import Menu, { type MenuItem } from './Menu.svelte';

  interface Props {
    lang: Lang;
    onOpenTitle: (id: number) => void;
    onPlay: (id: number) => void;
    /** The host's count of changes, once a list of the screens has another title. */
    onChanged: (changes: number) => void;
  }

  let { lang, onOpenTitle, onPlay, onChanged }: Props = $props();

  let menu: Menu;
  let shown = $state(false);
  let data = $state.raw<DetailResponse | null>(null);

  // Select held on a card, a finger held on it or the other button of a mouse.
  async function held(e: Event) {
    const card = (e.target as Element).closest<HTMLElement>('[data-title]');
    if (!card) return;
    e.preventDefault();
    data = await api.detail(Number(card.dataset.title)).catch(() => null);
    await tick();
    if (data && card.isConnected) menu.open(card);
  }

  // Its tick at once, then what the host holds, whatever came of the write.
  async function change(of: DetailResponse, patch: Partial<DetailResponse['detail']>, write: Promise<unknown>) {
    data = { ...of, detail: { ...of.detail, ...patch } };
    await write.catch(() => {});
    const read = await api.detail(of.item.id).catch(() => null);
    if (!read) return;
    if (data?.item.id === read.item.id) data = read;
    told = read.changes;
  }

  // told once the menu is closed: its card can go with the change, and is where the remote comes back to
  let told = $state(0);
  $effect(() => {
    if (!shown) onChanged(told);
  });

  let items = $derived.by((): MenuItem[] => {
    if (!data) return [];
    const of = data;
    const { item, detail, up_next: next } = of;
    const id = item.id;
    const episode = next ? formatEpisodeCode(next.season, next.episode, lang) : '';
    const started = (next ?? detail).resume_position_secs > 0;
    const play = translate(lang, started ? (episode ? 'detail.resumeEpisode' : 'detail.resume') : episode ? 'detail.playEpisode' : 'detail.play', { episode });
    const liked = detail.verdict === 'loved' || detail.verdict === 'up';
    const disliked = detail.verdict === 'down';
    const judge = (verdict: ApiVerdict | null) => void change(of, { verdict }, api.setVerdict(id, verdict));
    return [
      { label: play, run: () => onPlay(id) },
      { label: translate(lang, 'card.details'), run: () => onOpenTitle(id) },
      {
        label: translate(lang, detail.in_watchlist ? 'detail.inList' : 'detail.addToList'),
        checked: detail.in_watchlist,
        toggles: true,
        run: () => void change(of, { in_watchlist: !detail.in_watchlist }, api.setWatchlist(id, !detail.in_watchlist)),
      },
      {
        label: translate(lang, detail.watched ? 'detail.seen' : 'detail.markWatched'),
        checked: detail.watched,
        toggles: true,
        run: () => void change(of, { watched: !detail.watched }, api.markWatched(id, !detail.watched)),
      },
      { label: translate(lang, 'detail.like'), checked: liked, toggles: true, run: () => judge(liked ? null : 'up') },
      { label: translate(lang, 'detail.dislike'), checked: disliked, toggles: true, run: () => judge(disliked ? null : 'down') },
    ];
  });
</script>

<svelte:window oncontextmenu={held} />

<Menu bind:this={menu} bind:shown label={data?.item.name ?? ''} {items} />
