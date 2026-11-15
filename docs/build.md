# Building `ticket`

How the web UI gets into the binary, and how CI builds it. Day-to-day
workflow (dev world, gates) is in [DEVELOPMENT.md](DEVELOPMENT.md).

`cargo build` (any profile) never needs node.

## The committed SPA build

`ticket serve` serves the SPA from the rust-embed folder
`crates/ticket/spa/dist/`, which must exist at compile time. It holds the
**committed build output** of the `spa/` Vite project:

- `spa/` (repo root) is a Svelte 5 + TypeScript (strict) + Vite project,
  outside the cargo workspace.
- `npm run build` in `spa/` writes straight into `crates/ticket/spa/dist/`
  (clearing it first). The output is committed, so cargo builds, tests and
  gates run against checked-in bytes. Rebuild and commit when SPA sources
  change: `just spa`.
- The initial-JS budget is **≤ 300 KB gzip**, enforced by
  `spa/scripts/check-bundle-budget.mjs` (`npm run check:bundle`).
- `tests/server/spa.rs` serves the committed dist through the real binary
  (index, deep-link fallback, immutable hashed assets), so a stale or
  clobbered dist fails the Rust suite.

Embedding (rust-embed defaults):

- **Release** builds embed the bytes; the binary is self-contained.
  The release embed path is browser-tested by the `spa-release` CI job
  (`just e2e-release` locally).
- **Debug** builds read `crates/ticket/spa/dist/` from disk at runtime, so
  an SPA rebuild needs no Rust rebuild.
- `TICKET_SPA_DIR=<dir> ticket serve` serves assets from `<dir>` on any
  profile (path-traversal guarded). Hermetic tests use it instead of
  trusting the source tree.

## Byte-deterministic rebuilds

`npm run build` on unchanged sources reproduces the committed dist byte for
byte (`git status` stays clean after `just spa`). That lets reviewers diff a
dist change back to its source change. A rebuild that changes hashes for
unchanged sources is a build bug, not churn.

## Known caching seam

`/` serves `index.html` with `max-age=300` (deep routes are `no-cache`),
while a rebuild that rehashes asset names deletes the old files. A browser
holding a cached `/` from before a redeploy can request a deleted
`assets/index-<oldhash>.js` and get a 404 for up to five minutes; a hard
refresh fixes it. Accepted for a local tool. If it ever matters: serve `/`
with `no-cache`, or keep the previous asset generation for one cache window.

## CI

`.github/workflows/ci.yml`:

| Job | What it runs |
|---|---|
| `gate` | `cargo test` · `cargo clippy --all-targets -- -D warnings` · `cargo fmt --check` · `scripts/check-goldens.sh` (pure cargo; the committed dist serves it) |
| `embeddings` | `cargo test --features embeddings` · clippy with the feature |
| `spa` | `npm ci` · `npm run check` (tsc + svelte-check, warnings fail) · `npm test` (vitest) · `npm run build` · `npm run check:bundle` · `cargo build --bin ticket` · Playwright (`npm run test:e2e`) |
| `perf` | `cargo test --release perf_ -- --ignored --test-threads=1` |
| `dist-dry-run` | `cargo dist plan` against `[workspace.metadata.dist]` — manifest only, nothing is published |

`audit.yml` runs `cargo audit` (RustSec) and `npm audit --omit=dev` for the SPA.

Playwright needs no seeding step: `spa/playwright.config.ts` builds a
hermetic world at load (temp HOME + registry, project `KITE` seeded by
`scripts/dev-world.sh`) and serves it on port 7879.

A release build follows the same order: build the SPA into the embed
folder, then `cargo build --release`.
