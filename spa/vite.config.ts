// The SPA build (TCK-0023).
//
// - Dev: `/api` proxies to `ticket serve` on 127.0.0.1:7878 (TCK-0019's
//   dev loop — vite hot-reload against the real API). `changeOrigin` must
//   stay false: the server compares a write's `Origin` with its `Host`
//   (TCK-s46e), so both have to name the dev server. The string shorthand
//   (`'/api': 'http://…'`) turns it on.
// - Build: output goes STRAIGHT into the rust-embed folder
//   `crates/ticket/spa/dist` — a gitignored build artifact (TCK-n1kg,
//   ADR 0004). `emptyOutDir` clears the old tree first, so nothing else is
//   ever written there: a binary built without it serves a placeholder
//   page compiled into the Rust side (server/assets.rs).
// - Asset names: rollup's DEFAULT base64 hashes (`index-Cr6igu_x.js`) do
//   NOT match the serve-side immutable-cache heuristic
//   (crates/ticket/src/server/assets.rs `looks_like_hash`: >=8 ASCII
//   HEXDIGITS containing a digit) — those files would silently lose the
//   `immutable` header. TCK-hg07: rollup's own `hashCharacters: "hex"`
//   names every entry, lazy chunk and asset with a 12-char hex content
//   hash AT GENERATION, so the `import("./mermaid.core-<hash>.js")`
//   references inside chunks name the final files (the old post-write
//   rename, `hexAssetNames()`, broke them; the vite 7.3 css-post
//   `getHash is not a function` bug it worked around is gone in 7.3.8).
// - The bundle budget (initial JS <= 300 KB gzip) is checked by
//   `scripts/check-bundle-budget.mjs` (`npm run check:bundle`), wired
//   into the justfile and CI.
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [svelte()],
  // vitest must resolve svelte's CLIENT build (`mount` is server-error
  // otherwise) — the official testing recipe: add the browser condition
  // only under VITEST so `vite build`/`vite dev` are untouched.
  resolve: process.env.VITEST ? { conditions: ["browser"] } : undefined,
  server: {
    proxy: {
      '/api': { target: 'http://127.0.0.1:7878', changeOrigin: false },
    },
  },
  build: {
    outDir: '../crates/ticket/spa/dist',
    emptyOutDir: true,
    target: 'es2022',
    // The full mermaid package ships as lazy chunks (TCK-hg07, ~5 MB
    // raw); only the initial JS is budgeted (check-bundle-budget.mjs).
    chunkSizeWarningLimit: 1600,
    rollupOptions: {
      output: {
        hashCharacters: 'hex',
        entryFileNames: 'assets/[name]-[hash:12].js',
        chunkFileNames: 'assets/[name]-[hash:12].js',
        assetFileNames: 'assets/[name]-[hash:12][extname]',
      },
    },
  },
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.ts', 'tests/**/*.test.ts'],
    // jsdom has no layout; give tabbable (bits-ui) visible rects — see
    // tests/setup-dom.ts.
    setupFiles: ['tests/setup-dom.ts'],
    // TCK-0107: display stamps are LOCAL time — pin a non-UTC zone (with
    // DST) so the suite is deterministic and actually proves conversion.
    env: { TZ: 'America/New_York' },
  },
});
