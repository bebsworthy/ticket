# Building `ticket`

The Rust workspace builds with `cargo` alone — **node/npm is never
required for `cargo build`** (any profile). How the web UI fits in:

## The committed SPA build

`ticket serve` serves the SPA from the `rust-embed` folder
`crates/ticket/spa/dist/`. rust-embed requires that folder to **exist at
compile time**, which is why it once held a checked-in placeholder
("SPA lands in TCK-0023"). Since TCK-0023 the folder holds the **real,
committed build output** of the `spa/` vite project:

- `spa/` (repo root) is a workspace-external npm project (Svelte 5 +
  vite + TS strict; node via nvm per CONVENTIONS).
- `npm run build` in `spa/` writes **directly into
  `crates/ticket/spa/dist`** (`emptyOutDir` clears the old tree first),
  and the output is committed — that is what keeps every cargo profile
  node-free: `cargo build`, `cargo test`, and all gates run against the
  checked-in bytes. Rebuild + commit when SPA sources change.
- The bundle budget (initial JS ≤ 300 KB gzip, the "local tool feels
  instant" requirement) is enforced by `spa/scripts/check-bundle-budget.mjs`
  (`npm run check:bundle`), part of `just check-spa` and CI.
- `tests/spa_serve.rs` smoke-serves the committed dist through the real
  binary (index, deep-link fallback, immutable hashed assets), so a
  stale or clobbered dist fails the rust suite, not the user.

Embedding behavior (rust-embed defaults):

- **Release** builds embed the folder's bytes into the binary — the
  released `ticket` is fully self-contained.
- **Debug** builds read `crates/ticket/spa/dist/` **from disk at
  runtime** (so SPA edits do not need a binary rebuild). Hermetic tests
  therefore inject `$TICKET_SPA_DIR` instead of trusting the source tree
  (the TCK-0019 suite; the TCK-0023 smoke deliberately points
  `$TICKET_SPA_DIR` at the repo dist — that artifact is the thing under
  test).

## Dev mode: serving from disk

```
TICKET_SPA_DIR=/path/to/spa/dist ticket serve
```

serves assets straight from that directory on any profile (the M3 dev
loop: rebuild the SPA, refresh the browser, never rebuild Rust). Disk
reads are traversal-guarded (normal path components only). The `spa/`
dev loop itself is `npm run dev` inside `spa/` — vite proxies `/api` to
`ticket serve` on 127.0.0.1:7878 for hot-reload against the real API.

## Byte-deterministic dist rebuilds

A fresh `npm run build` on an unchanged `spa/` source tree reproduces the
committed `crates/ticket/spa/dist/` **byte-identically** (verified at
every milestone gate since TCK-0023: `git status` shows no dist entries
after a rebuild). This is what makes the committed dist trustworthy: the
rust gates always run against bytes that a CI rebuild can confirm, and a
reviewer can diff a dist change back to the SPA-source change that
caused it. If a rebuild ever produces a different hash for the same
sources, treat it as a build bug, not churn.

## The stale-index redeploy seam (known, accepted)

The one caching seam in the serve design (TCK-0019 finding, carried on
record through TCK-0023/GATE-3, named here by TCK-0031): **the exact `/`
route serves `index.html` with `max-age=300`** (deep routes are
`no-cache`), while vite's `emptyOutDir` **wipes the old hashed assets
when a rebuild rehashes their filenames**. A browser holding a ≤300 s
old `/` can therefore request a just-wiped `assets/index-<oldhash>.js`
after a redeploy and 404 until the index cache expires (a hard refresh
heals immediately). Blast radius is one local tool for at most five
minutes after a redeploy of a debug-build `$TICKET_SPA_DIR` or a
release-binary swap; v1 accepts it. If it ever matters, the fix is one
of: serve `/` with `no-cache` (deep routes already do), or keep the
previous asset generation alongside the new one for one cache window —
both one-line-ish, deliberately not spent now (Q-031 spirit: nothing
ships here that is not needed).

## CI / release choreography

The `spa` CI job (TCK-0023) mirrors `just check-spa` plus the browser
smoke:

1. `npm ci` in `spa/` (lockfile-pinned; node 24 via setup-node),
2. `npm run check` (tsc strict, then svelte-check over the `.svelte` files — warnings fail) and `npm test` (vitest + jsdom),
3. `npm run build` — rebuilds the embed folder fresh,
4. `npm run check:bundle` — the ≤ 300 KB gzip budget,
5. `cargo build --bin ticket`, then seed the disposable workspace project
   (GATE-4 F1: a fresh checkout ships the committed `.ticket/config.toml`
   but no database — `ticket project register` + `ticket sync` adopts
   docs/tasks into the runner's DB, so the specs exercise real data in
   the dogfood's permanent all-done state), then the Playwright smoke
   (`npx playwright install --with-deps chromium` +
   `npm run test:e2e`) against `ticket serve` + the fresh build.

The rust `gate` job stays pure cargo (the committed dist serves it), and
the release flow is the same ordering: build the SPA into the embed
folder, then `cargo build --release` embeds those bytes.

Also in CI (TCK-0031): the `perf` job runs
`cargo test --release perf_ -- --ignored --test-threads=1`
(budgets over a generated 10k-ticket fixture — guardrails, not tuning;
serial is REQUIRED: the perf tests share one fixture world, and parallel
test threads let the budget runs overlap the sibling 30k-file
`sync --repair` tests), and the `dist-dry-run` job runs
`cargo dist plan` against the committed
`[workspace.metadata.dist]` config — manifest only, **no publishing**
(Q-031: distribution postponed; the config rots visibly instead of in
someone's memory).

## Local gates

`just check` = cargo test / clippy / fmt / goldens **+ `just check-spa`**
(npm ci, tsc, vitest, build, bundle budget). `just check-spa` sources nvm
(node is not on the default PATH — CONVENTIONS). The Playwright e2e is
`npm run test:e2e` inside `spa/` after a `cargo build` (CI runs it; it is
not part of `just check` to keep the gate browser-free). The perf
budgets are `cargo test --release perf_ -- --ignored --test-threads=1`
(CI's `perf` job; locally on-demand — the 10k fixture takes a couple of
minutes to generate; the serial flag is load-bearing for the same reason
as in CI — the tests share one fixture world).
