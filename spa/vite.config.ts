// The SPA build (TCK-0023).
//
// - Dev: `/api` proxies to `ticket serve` on 127.0.0.1:7878 (TCK-0019's
//   dev loop — vite hot-reload against the real API).
// - Build: output goes STRAIGHT into the rust-embed folder
//   `crates/ticket/spa/dist` — a gitignored build artifact (TCK-n1kg,
//   ADR 0004). `emptyOutDir` clears the old tree first, so nothing else is
//   ever written there: a binary built without it serves a placeholder
//   page compiled into the Rust side (server/assets.rs).
// - Asset names: rollup's DEFAULT base64 hashes (`index-Cr6igu_x.js`) do
//   NOT match the serve-side immutable-cache heuristic
//   (crates/ticket/src/server/assets.rs `looks_like_hash`: >=8 ASCII
//   HEXDIGITS containing a digit) — those files would silently lose the
//   `immutable` header. `hashCharacters: 'base16'` would fix it but trips
//   a vite 7.3 css-post bug (`getHash is not a function`), so
//   `hexAssetNames()` renames every emitted asset to a sha256-content
//   HEX hash in `generateBundle` instead (single entry chunk + one css:
//   the only cross-references live in index.html, which vite renders
//   after this hook from the final file names).
// - The bundle budget (initial JS <= 300 KB gzip) is checked by
//   `scripts/check-bundle-budget.mjs` (`npm run check:bundle`), wired
//   into the justfile and CI.
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { Plugin } from "vite";
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';

/**
 * After the write, rename every `assets/<stem>-<hash>.<ext>` to a
 * 12-hex-char sha256 of its CONTENT and rewrite index.html to match.
 * Idempotent: an already-hex name hashes to itself. (Done on disk rather
 * than in `generateBundle` because vite captures the CSS <link> href
 * before plugin rename hooks — only a post-write pass covers both the
 * JS src and the CSS href deterministically.)
 */
function hexAssetNames(): Plugin {
  return {
    name: 'ticket-hex-asset-names',
    closeBundle() {
      const dist = resolve(process.cwd(), '../crates/ticket/spa/dist');
      const assetsDir = join(dist, 'assets');
      const htmlPath = join(dist, 'index.html');
      let html = readFileSync(htmlPath, 'utf8');
      for (const file of readdirSync(assetsDir)) {
        const match = /^(.+)-[A-Za-z0-9_$-]+(\.[a-z]+)$/.exec(file);
        if (!match) continue;
        const [, stem, ext] = match;
        const bytes = readFileSync(join(assetsDir, file));
        const hex = createHash('sha256').update(bytes).digest('hex').slice(0, 12);
        const next = `${stem}-${hex}${ext}`;
        if (next !== file) renameSync(join(assetsDir, file), join(assetsDir, next));
        html = html.split(file).join(next);
      }
      writeFileSync(htmlPath, html);
    },
  };
}

export default defineConfig({
  plugins: [svelte(), hexAssetNames()],
  // vitest must resolve svelte's CLIENT build (`mount` is server-error
  // otherwise) — the official testing recipe: add the browser condition
  // only under VITEST so `vite build`/`vite dev` are untouched.
  resolve: process.env.VITEST ? { conditions: ["browser"] } : undefined,
  server: {
    proxy: {
      '/api': 'http://127.0.0.1:7878',
    },
  },
  build: {
    outDir: '../crates/ticket/spa/dist',
    emptyOutDir: true,
    target: 'es2022',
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
