import { api } from './api.ts';
import { sanitizePlayerPrefs, type PlayerPrefs } from './prefs.ts';

/** How the player shows a film: read from the host at launch, each change kept there. */
export const playerPrefs = $state(sanitizePlayerPrefs({}));

export function savePlayerPrefs(patch: Partial<PlayerPrefs>): void {
  Object.assign(playerPrefs, patch);
  void api.patchPrefs({ player: { ...playerPrefs } }).catch(() => {});
}
