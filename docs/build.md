# Building `ticket`

How the web UI gets into the binary, and how CI builds it. Day-to-day
workflow (dev world, gates) is in [DEVELOPMENT.md](DEVELOPMENT.md).

`cargo build` (any profile) never needs node. Without a built SPA the
binary still compiles and serves a placeholder page instead of the UI.

## The SPA build

`ticket serve` serves the SPA from the rust-embed folder
`crates/ticket/spa/dist/`. It holds the build output of the `spa/` Vite
project and is a **gitignored build artifact** (ADR 0004):

- `spa/` (repo root) is a Svelte 5 + TypeScript (strict) + Vite project,
  outside the cargo workspace.
- `npm run build` in `spa/` (`just spa`) writes straight into
  `crates/ticket/spa/dist/`, clearing it first. A fresh clone has no dist:
  run `just spa` once (`just dev` does it when the dist is missing;
  `just check`, `just build`, `just install` and `just e2e*` always rebuild
  it first).
- The initial-JS budget is **≤ 300 KB gzip**, enforced by
  `spa/scripts/check-bundle-budget.mjs` (`npm run check:bundle`). See
  "Lazy chunks and the bundle gate" below.
- `tests/server/spa.rs` checks the serve semantics against a hermetic
  fixture SPA (always), the real dist through the binary (skipped when
  unbuilt; `TICKET_REQUIRE_SPA=1` makes a missing dist fail), and the
  placeholder (only when dist is absent).

### Without the SPA: the placeholder

`#[allow_missing = true]` on the rust-embed derive keeps every profile
compiling when `dist/` is missing. The embedded backend then answers `/`
(and, through the history fallback, every deep link) with the compiled-in
`PLACEHOLDER_INDEX` (`server/assets.rs`): a self-contained page marked
`<meta name="ticket-spa" content="placeholder">` that says the UI was not
built. The JSON API under `/api` is unaffected, and `ticket serve` prints
one `warning: web UI not built into this binary …` line on stderr. The
placeholder is never written into dist (vite's `emptyOutDir` would wipe it).
`TICKET_SPA_DIR` disk mode has no fallback: a missing file is a miss.

Embedding (rust-embed defaults):

- **Release** builds embed the bytes; the binary is self-contained.
  `crates/ticket/build.rs` keeps that embed fresh: on release-like builds
  (no debug assertions) it tracks `spa/dist` and exports
  `TICKET_SPA_STAMP`, a content hash of every dist file (or `absent`),
  which `assets.rs` reads with `env!`. A changed dist changes the stamp,
  rustc recompiles the crate, and the derive re-embeds — so `just spa` +
  `cargo build --release` picks the new UI up without touching Rust
  sources. (rust-embed alone only tracks files that existed when the crate
  compiled: a release build made before `just spa` would keep the
  placeholder forever.) Without a dist, a release build prints
  `warning: building without the web UI …`.
- **Debug** builds read `crates/ticket/spa/dist/` from disk at runtime, so
  an SPA rebuild needs no Rust rebuild (and `build.rs` tracks nothing).
- `TICKET_REQUIRE_SPA=1` (any profile) makes `build.rs` fail the build
  unless dist holds a real build (`index.html` with `id="app"` and without
  the placeholder marker, at least one `assets/*.js`). `just install`,
  `just e2e-release`, the CI `spa`/`spa-release` jobs and the release
  build-setup set it.
- `TICKET_SPA_DIR=<dir> ticket serve` serves assets from `<dir>` on any
  profile (path-traversal guarded). Hermetic tests use it instead of
  trusting the source tree.

## Lazy chunks and the bundle gate

The mermaid renderer (TCK-hg07) is code-split: `import("mermaid")` in
`spa/src/lib/markdown/mermaid.ts` runs only when a rendered page holds a
mermaid fence, and mermaid in turn imports each diagram type lazily. The
dist therefore holds one entry chunk (`index-<hash>.js`, named in
`index.html`) plus ~57 lazy chunks (~5 MB raw, ~1.5 MB gzip — elk, cytoscape,
katex and friends are fetched only by the diagrams that need them).

- **Names.** Rollup writes every entry, chunk and asset as
  `[name]-[hash:12]` with `hashCharacters: "hex"` (`vite.config.ts`), so
  the `import("./mermaid.core-<hash>.js")` strings inside chunks already
  name the final files. Hex is what earns `Cache-Control: immutable`
  (`server/assets.rs` `looks_like_hash`: ≥ 8 hex chars with a digit), for
  the lazy chunks too. (The old post-write `hexAssetNames()` rename could
  not rewrite those inner references.)
- **The gate.** `check-bundle-budget.mjs` follows the entry's static
  imports (`import … from`, `export … from`) transitively: that set is the
  initial JS, budgeted at 300 KB gzip. Lazy chunks are listed separately;
  the gate fails if a `mermaid` chunk lands in the initial set, or if all
  JS together passes a 2 MB gzip ceiling (accidental growth).

## Byte-deterministic rebuilds

`npm run build` on unchanged sources reproduces the dist byte for byte. CI
builds twice and `diff -r`s the results. A rebuild that changes hashes for
unchanged sources is a build bug, not churn.

## Known caching seam

`/` serves `index.html` with `max-age=300` (deep routes are `no-cache`),
while a rebuild that rehashes asset names deletes the old files. A browser
holding a cached `/` from before a redeploy can request a deleted
`assets/index-<oldhash>.js` and get a 404 for up to five minutes; a hard
refresh fixes it. Accepted for a local tool. If it ever matters: serve `/`
with `no-cache`, or keep the previous asset generation for one cache window.

The seam also hits lazy imports: an app loaded before an upgrade asks for
the old `mermaid.core-<oldhash>.js` the first time it meets a diagram. The
diagram pass catches the failed import, keeps the fence's source visible
and warns `diagram renderer failed to load — reload the page`; a reload
fixes it.

## CI

`.github/workflows/ci.yml`:

| Job | What it runs |
|---|---|
| `gate` | `cargo test` · `cargo clippy --all-targets -- -D warnings` · `cargo fmt --check` · `scripts/check-goldens.sh` (pure cargo, no node: no dist, so the placeholder path compiles and the placeholder serve test runs) |
| `embeddings` | `cargo test --features embeddings` · clippy with the feature |
| `spa` | `npm ci` · `npm run check` (tsc + svelte-check, warnings fail) · `npm test` (vitest) · `npm run build` · `npm run check:bundle` · a second `npm run build` + `diff -r` (determinism) · `cargo build --bin ticket` · `TICKET_REQUIRE_SPA=1 cargo test --test server spa::` (real-dist tests) · Playwright (`npm run test:e2e`) |
| `spa-release` | `npm run build` · `TICKET_REQUIRE_SPA=1 cargo build --release` · dist moved away · Playwright on the embedded SPA (`embedded.spec.ts`) |
| `perf` | `cargo test --release perf_ -- --ignored --test-threads=1` |
| `dist-dry-run` | `cargo dist plan` against `[workspace.metadata.dist]` — manifest only, nothing is published |

`audit.yml` runs `cargo audit` (RustSec) and `npm audit --omit=dev` for the SPA.

Playwright needs no seeding step: `spa/playwright.config.ts` builds a
hermetic world at load (temp HOME + registry, project `KITE` seeded by
`scripts/dev-world.sh`) and serves it on port 7879.

## Release

Distribution is postponed (no release workflow is generated; `cargo dist
plan` only). The release pipeline is wired anyway, so a release can never
embed the placeholder:

- `[workspace.metadata.dist]` sets `github-build-setup =
  "../build-setup.yml"` (cargo-dist resolves it against
  `.github/workflows/`). cargo-dist injects those steps into every
  `build-local-artifacts` job of the generated `release.yml`, after the
  Rust toolchain setup and before `dist build`.
- `.github/build-setup.yml` installs node 24, runs `npm ci` and
  `npm run build` in `spa/`, and sets `TICKET_REQUIRE_SPA=1` for the rest
  of the job. It lives outside `workflows/` so GitHub never runs it as a
  workflow.
- When distribution is un-postponed: `dist generate` writes `release.yml`
  with those steps included; verify they appear in its `build-local-artifacts` job.

A manual release build follows the same order: `just spa`, then
`TICKET_REQUIRE_SPA=1 cargo build --release`.
