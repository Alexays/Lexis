import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { it } from 'node:test';
import { compile } from 'svelte/compiler';
import { render } from 'svelte/server';

// The runes of the store it reads, which stays as it starts.
Object.assign(globalThis, { $state: { raw: <T>(value: T) => value }, $derived: <T>(value: T) => value });

// The card is compiled for the server and rendered as it stands before its picture has loaded.
it('draws the monogram under a poster that has not loaded yet', async () => {
  const source = readFileSync(new URL('../src/components/PosterCard.svelte', import.meta.url), 'utf8');
  const { js } = compile(source, { generate: 'server', filename: 'PosterCard.svelte' });
  const out = new URL('../node_modules/.cache/poster-test/PosterCard.js', import.meta.url);
  mkdirSync(new URL('.', out), { recursive: true });
  writeFileSync(out, js.code.replaceAll("'../lib/", `'${new URL('../src/lib/', import.meta.url).href}`));
  const PosterCard = (await import(out.href)).default;

  const item = { id: 7, kind: 'movie', name: 'The Quiet Harbor', year: 2019, file_count: 1, first_file_id: 7 };
  const { body } = render(PosterCard, { props: { item, lang: 'en', onOpen: () => {} } });

  assert.match(body, /<img/);
  assert.match(body, /class="monogram[^"]*">QH</);
});
