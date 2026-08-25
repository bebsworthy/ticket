# Building `ticket`

The Rust workspace builds with `cargo` alone — **node/npm is never
required for `cargo build`** (any profile). How the web UI fits in:

## The placeholder contract

`ticket serve` serves the SPA from the `rust-embed` folder
`crates/ticket/spa/dist/`. rust-embed requires that folder to **exist at
compile time**, so the repo checks in a minimal placeholder
(`crates/ticket/spa/dist/index.html`, marker: "SPA lands in TCK-0023").
That keeps the binary buildable before the real SPA exists — `cargo
build`, `cargo test`, and every gate run node-free.

Embedding behavior (rust-embed defaults):

- **Release** builds embed the folder's bytes into the binary — the
  released `ticket` is fully self-contained.
- **Debug** builds read `crates/ticket/spa/dist/` **from disk at
  runtime** (so SPA edits do not need a binary rebuild). Hermetic tests
  therefore inject `$TICKET_SPA_DIR` instead of trusting the source tree.

## Dev mode: serving from disk

```
TICKET_SPA_DIR=/path/to/spa/dist ticket serve
```

serves assets straight from that directory on any profile (the M3 dev
loop: rebuild the SPA, refresh the browser, never rebuild Rust). Disk
reads are traversal-guarded (normal path components only).

## CI / release choreography (once the real SPA lands — TCK-0023)

`spa/` will be a workspace-external npm project. The release job:

1. builds the SPA (`npm ci && npm run build`) into the embed folder
   (`crates/ticket/spa/dist/`, or the folder the npm build outputs to),
2. then builds/releases the binary (`cargo build --release`), embedding
   the freshly built assets.

Until TCK-0023 the placeholder stands in for step 1, so CI runs pure
cargo with no node step. The justfile/CI plumbing for the real SPA lands
with TCK-0023 (GATE-2 decision — SPA build checks join the §10 gates when
there is a real SPA to build).
