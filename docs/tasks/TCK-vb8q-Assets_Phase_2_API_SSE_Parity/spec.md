# Assets phase 2 — API, SSE, parity

Design of record: TCK-4kfv; blocked by TCK-jj2s (needs store cores, mirror
files, revision digest in place).

## Steps

1. **server/api.rs routes**
   - `GET /api/tasks/{id}/assets` → metadata list (no bytes).
   - `POST /api/tasks/{id}/assets?filename=<name>` — body = raw bytes
     (no multipart; matches the raw-body pattern). `MAX_BODY` already caps at
     16 MiB; assert the over-cap response and CLI parity (`Invalid` error,
     same message constants). Optional `?caption=`.
   - `GET /api/tasks/{id}/assets/{aid}` — bytes streamed from the mirror file
     (tokio fs, not DB). `ETag: <sha256>` + `If-None-Match` → 304;
     `X-Content-Type-Options: nosniff`; `Content-Type` = sniffed mime.
     Inline allowlist: `image/png|jpeg|gif|webp`, `application/pdf` →
     `Content-Disposition: inline; filename="…"`; everything else —
     including svg, explicitly — → `application/octet-stream` +
     `Content-Disposition: attachment`.
   - `PATCH …/{aid}` → caption only. `DELETE …/{aid}` → soft delete
     (+ file removal via the shared core).
2. **GET /api/tasks/{id}** — additive `assets: Asset[]` metadata field
   (update parity fixtures and SPA types in TCK-asj4).
3. **SSE** — new `asset` delta kind in `server/events.rs`; the revision
   fingerprint already moves (phase 1), so external CLI writes reach open
   browsers without watcher changes beyond the kind mapping.
4. **Parity harness** (`tests/`): add/list/get/remove CLI ↔ API equivalence,
   incl. byte equality through `asset get` vs the byte route, header
   assertions (disposition/nosniff/etag/304), envelope shapes.
5. **Docs** — SPEC §7 route table + CHANGELOG, same commit.

## Gates

`cargo test` (api + parity), `cargo test --features embeddings`,
`clippy -D warnings`, `fmt`, `check-goldens.sh` untouched-leg sanity.
Commit: `feat(TCK-vb8q): …`.


## Planning correction (2026-09-09)

The SSE step cannot lean on "the revision fingerprint already moves" — the
as-built TCK-jj2s deliberately leaves the revision untouched (sibling
invariance). Add an asset fingerprint to the watcher instead (the
link-fingerprint precedent: count + max rowid per ticket), emitting the
`asset` delta kind for external CLI writes.
