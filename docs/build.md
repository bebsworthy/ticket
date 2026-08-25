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

## CI / release choreography

The `spa` CI job (TCK-0023) mirrors `just check-spa` plus the browser
smoke:

1. `npm ci` in `spa/` (lockfile-pinned; node 24 via setup-node),
2. `npm run check` (tsc strict) and `npm test` (vitest + jsdom),
3. `npm run build` — rebuilds the embed folder fresh,
4. `npm run check:bundle` — the ≤ 300 KB gzip budget,
5. `cargo build --bin ticket`, then the Playwright smoke
   (`npx playwright install --with-deps chromium` +
   `npm run test:e2e`) against `ticket serve` + the fresh build.

The rust `gate` job stays pure cargo (the committed dist serves it), and
the release flow is the same ordering: build the SPA into the embed
folder, then `cargo build --release` embeds those bytes.

## Local gates

`just check` = cargo test / clippy / fmt / goldens **+ `just check-spa`**
(npm ci, tsc, vitest, build, bundle budget). `just check-spa` sources nvm
(node is not on the default PATH — CONVENTIONS). The Playwright e2e is
`npm run test:e2e` inside `spa/` after a `cargo build` (CI runs it; it is
not part of `just check` to keep the gate browser-free).
