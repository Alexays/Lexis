import { readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// A scoped class is written on every element and rule, so it is kept short: each component of src is
// numbered in path order, which no two share; one from elsewhere (a test's) keeps four letters of its hash.
// The underscore keeps them apart from the classes written by hand, none of which starts with one.
const root = fileURLToPath(new URL('.', import.meta.url));
const components = (readdirSync(resolve(root, 'src'), { recursive: true }) as string[])
  .filter((f) => f.endsWith('.svelte'))
  .sort()
  .map((f) => resolve(root, 'src', f));

export default defineConfig({
  plugins: [
    svelte({
      compilerOptions: {
        cssHash: ({ hash, css, filename }) => {
          const n = filename ? components.indexOf(resolve(root, filename)) : -1;
          return n < 0 ? `_${hash(css).slice(0, 4)}` : `_${n.toString(36)}`;
        },
      },
    }),
  ],
  build: {
    target: 'es2022',
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
    cssCodeSplit: false,
    // the engine preloads modules by itself
    modulePreload: { polyfill: false },
  },
  server: {
    port: 5173,
    strictPort: true,
  },
});
