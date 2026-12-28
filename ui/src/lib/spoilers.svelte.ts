import { api } from './api.ts';
import { VEIL } from './picture.ts';
import type { EpisodeRef } from './types.ts';

/** Shared reactive toggle for blurring unwatched episode stills and hiding their titles. */
export const spoilers = $state({ hide: true });

/** The address of an episode's picture, out of focus while the episode is not to be told of yet. */
export const still = ({ file_id, watched }: Pick<EpisodeRef, 'file_id' | 'watched'>) =>
  api.artworkUrl('still', file_id) + (spoilers.hide && !watched ? VEIL : '');
