// Build the same player with audio muted before the source is attached.
import { build } from 'vite';
import { readFileSync, writeFileSync } from 'node:fs';

const root = import.meta.dirname;
let muted = false;
await build({
  root,
  build: { outDir: 'dist-muted' },
  plugins: [{
    name: 'muted-player',
    enforce: 'pre',
    load(id) {
      if (id !== root + '/src/screens/PlayerScreen.svelte') return;
      const code = readFileSync(id, 'utf8');
      if (code.split('<video').length !== 2 || !code.includes('src={mediaSrc}'))
        throw new Error('check the player video template');
      muted = true;
      return code.replace('<video', '<video muted');
    },
  }],
});
if (!muted) throw new Error('missing player');
writeFileSync(root + '/dist-muted/.muted', '');
