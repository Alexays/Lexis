import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

const scoped = new Map<string, string | undefined>();

export default defineConfig({
  // A scoped class is written on every element and rule, so it is kept short: four letters of the
  // hash, and a build that would give two components the same one fails rather than mix their styles.
  plugins: [
    svelte({
      compilerOptions: {
        cssHash: ({ hash, css, filename }) => {
          const id = `s${hash(css).slice(0, 4)}`;
          if ((scoped.get(id) ?? filename) !== filename) throw new Error(`${filename} and ${scoped.get(id)} share ${id}`);
          scoped.set(id, filename);
          return id;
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
  },
  server: {
    port: 5173,
    strictPort: true,
  },
});
