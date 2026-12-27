<script lang="ts">
  import { tick } from 'svelte';
  import { api } from '../lib/api.ts';
  import { formatEpisodeCode } from '../lib/format.ts';
  import { translate } from '../lib/i18n.ts';
  import type { DetailResponse, Lang } from '../lib/types.ts';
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

  async function change(id: number, write: Promise<unknown>) {
    try {
      await write;
      onChanged((await api.detail(id)).changes);
    } catch {
      // refused: the lists stay as they were
    }
  }

  let items = $derived.by((): MenuItem[] => {
    if (!data) return [];
    const { item, detail, up_next: next } = data;
    const id = item.id;
    const episode = next ? formatEpisodeCode(next.season, next.episode, lang) : '';
    const started = (next ?? detail).resume_position_secs > 0;
    const play = translate(lang, started ? (episode ? 'detail.resumeEpisode' : 'detail.resume') : episode ? 'detail.playEpisode' : 'detail.play', { episode });
    const liked = detail.verdict === 'loved' || detail.verdict === 'up';
    const disliked = detail.verdict === 'down';
    return [
      { label: play, run: () => onPlay(id) },
      { label: translate(lang, 'card.details'), run: () => onOpenTitle(id) },
      {
        label: translate(lang, detail.in_watchlist ? 'detail.inList' : 'detail.addToList'),
        checked: detail.in_watchlist,
        run: () => void change(id, api.setWatchlist(id, !detail.in_watchlist)),
      },
      {
        label: translate(lang, detail.watched ? 'detail.seen' : 'detail.markWatched'),
        checked: detail.watched,
        run: () => void change(id, api.markWatched(id, !detail.watched)),
      },
      { label: translate(lang, 'detail.like'), checked: liked, run: () => void api.setVerdict(id, liked ? null : 'up').catch(() => {}) },
      { label: translate(lang, 'detail.dislike'), checked: disliked, run: () => void api.setVerdict(id, disliked ? null : 'down').catch(() => {}) },
    ];
  });
</script>

<svelte:window oncontextmenu={held} />

<Menu bind:this={menu} label={data?.item.name ?? ''} {items} />
