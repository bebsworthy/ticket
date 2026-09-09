# Asset attachments — design proposal

Attach media (screenshots, mockups, PDFs) to tickets, referenceable from CLI,
web UI, and description/spec markdown, surviving git sync like the rest of the
mirror.

## Constraints inherited from the architecture

- SQLite is authoritative; mirror files are projections (invariant 1). The DB
  is gitignored (`/.ticket/*.db*` — "DB is not source"); `docs/tasks/` is what
  git actually syncs between machines.
- Migrations are append-only → this is schema v6, `STORAGE_SCHEMA_VERSION` 6.
- Frozen contracts: CLI tree/help, markdown output (`MD_FMT_VERSION` + goldens),
  JSON envelope. Additive-only changes ship without a version bump (precedent
  TCK-0013/0016/0041/0064): render new sections/commands only when content
  exists, add a dated paired-marker paragraph next to `MD_FMT_VERSION`.
- Server bodies are capped at `MAX_BODY` = 16 MiB; loopback-only, no auth.
- SPA budget ≤ 300 KB gzip initial JS; markdown renderer sanitizes by
  construction (no innerHTML; scheme-guarded image srcs, TCK-0024).
- Everything tested hermetically; repo root is the live dogfood project.

## Recommended shape: file-authoritative bytes, metadata in the DB

Asset bytes live exactly once locally — as the committed mirror file
`docs/tasks/<ID>-<slug>/assets/<safe-filename>`. The DB row is metadata only
(id, filename, sniffed mime, size, sha256, caption, timestamps). Git remains
the durability and recovery medium for bytes, exactly as it already is for
the description and spec text.

Why not BLOBs in SQLite (the first draft's recommendation, withdrawn):

- The DB should hold what the engine computes over — desc/spec bytes feed
  hashes, revision, FTS, embeddings, and CLI rendering. Nothing computes over
  asset bytes; only the server serves them, and it can stream them from disk.
  A BLOB would be cold weight in the working store.
- Copies: BLOB residency means three local copies of every asset (DB + WAL
  churn + working file) for data git already keeps twice (worktree + history).
  `.ticket/ticket.db` is 6.3 MB today and should stay lean; media would grow
  it by orders of magnitude.
- Recovery does not need the DB: a deleted asset file is recoverable from git
  history, and the row's sha256 detects tamper/corruption without holding the
  bytes.
- The committed side becomes self-sufficient: a fresh clone + `ticket sync`
  rebuilds every asset row by hashing and sniffing. The mirror already has
  DB-only exceptions (comments; questions are a generated, never-imported
  view); this adds a file-authoritative exception in the same spirit as
  `_board.md`'s pure-projection drift policy.

The one real regression vs DB-blobs: `sync --repair` cannot fabricate a
deleted asset's bytes. A missing file with a live row becomes needs-attention
(exit 2 / HTTP 409) with the hint "restore from git history or
`ticket task <ID> asset remove`". Accepted: git is already the recovery path
for every other artifact in the task dir.

## Storage

```sql
-- migration v6 (append-only) — metadata only, no content column
CREATE TABLE assets (
  id         TEXT PRIMARY KEY,     -- a-000012, counters name "asset"
  ticket     TEXT NOT NULL REFERENCES tickets(id),
  filename   TEXT NOT NULL,        -- sanitized display name, kept original-ish
  mime       TEXT NOT NULL,        -- sniffed from magic bytes at add time
  size       INTEGER NOT NULL,
  sha256     TEXT NOT NULL,
  caption    TEXT,                 -- optional alt/caption text
  created_at TEXT NOT NULL,
  deleted_at TEXT                  -- soft delete, house pattern
);
CREATE INDEX idx_assets_ticket ON assets(ticket) WHERE deleted_at IS NULL;
```

- Counter `asset` in `counters` (same `BEGIN IMMEDIATE` allocation as
  comment/question).
- The row's sha256 is the integrity anchor: sync/audit verifies file bytes
  against it without the DB holding a copy.
- Revision: `hashes.rs` composite folds a digest over sorted
  `(id, filename, sha256)` of live assets; empty set = identical bytes to the
  current formula, so no one-time churn of existing tickets.
- FTS: `reindex_ticket_in_tx` gains `source='asset'` rows for filename +
  caption so `ticket search screenshot` finds the ticket. Embeddings chunking
  ignores assets in v1.
- Purge cascades (`ON DELETE CASCADE`); soft delete/restore ride the ticket.
- Size cap 16 MiB per file (matches `MAX_BODY`, so CLI and API parity hold).
- Mime: sniff magic bytes (png/jpeg/gif/webp/pdf); fallback
  `application/octet-stream`. Filenames sanitized (basename, no separators or
  control chars, ≤ 80 bytes, `-2` collision suffix).

## Sync & mirror

Task dirs gain an `assets/` subdir. `classify_mirror_file` learns
`<dir>/assets/<name>`; the extra-dir audit exempts `assets/`; dir rename
(`git mv`) carries it for free; one `mirror_state` row per asset file.

The engine applies with three small, explicit rules (not literally unchanged
from the text-only mirror, as the first draft claimed):

1. **Write order is file-first.** Copy into `assets/` (temp + rename) before
   the row's transaction commits, then record `mirror_state`. Crash windows:
   file-without-row → orphan adoption picks it up; row committed but
   mirror_state missing/stale → drift compare → auto-import. Both heal.
2. **Orphan adoption.** `adopt_dir` extension imports unregistered asset
   files by hashing + sniffing — covers fresh clones and dropped-in files.
3. **Byte drift: the file wins; metadata merges.** A hand-replaced file
   auto-imports (new sha/size/mime; id and caption preserved). CLI metadata
   edits touch disjoint fields, so the two merge rather than conflict. The
   only genuine conflicts are existential: file present + row soft-deleted
   (`--keep-db` purges the file, `--keep-file` re-registers), and row live +
   file missing (needs-attention, never auto-decided). Every destructive step
   archives to lost+found first.

Kill-point tests extend to the file-first windows. Perf note: sync hashes
media bytes under either residency; sha256 ≈ GB/s so budgets hold; the 10k
fixture stays asset-free.

## API

- `GET /api/tasks/{id}/assets` → metadata list (no bytes).
- `POST /api/tasks/{id}/assets?filename=<name>` body = raw bytes
  (`Content-Type` informational only). No multipart — matches the raw-bytes
  body pattern already used; `MAX_BODY` caps it.
- `GET /api/tasks/{id}/assets/{aid}` → bytes streamed from the mirror file
  (disk, not DB); `ETag: sha256` + 304; `X-Content-Type-Options: nosniff`;
  inline only for the allowlist (png/jpeg/gif/webp/pdf), everything else
  `Content-Disposition: attachment` + `application/octet-stream` (SVG is an
  XSS vector — never inline).
- `DELETE …/assets/{aid}` → soft delete + file removal; `PATCH` for caption.
- `GET /api/tasks/{id}` gains an additive `assets` summary field.
- SSE: new `asset` delta kind; the revision fingerprint already moves, so
  external CLI writes reach open browsers.
- Parity harness extended to the new routes.

## CLI UX

```
ticket task <ID> asset add <PATH> | -        [--name <file>] [--caption <text>]
ticket task <ID> asset list
ticket task <ID> asset get <ASSET> [-o <file>]   # refuses TTY stdout
ticket task <ID> asset remove <ASSET>
```

- `-` reads raw bytes from stdin (`read_stdin_bytes` precedent) so agents can
  pipe screenshots.
- House spellings (`list`/`remove`), `AssetCommand` enum + `TaskIdCommand`
  arm, dispatch in `run_task`; `live_command_paths` splices it automatically
  but `tests/skill.rs` pins SKILL.md → same-diff update.
- `task show` gains `## Assets` (id, filename, size, sha8, caption) rendered
  only when non-empty → existing goldens byte-identical; new golden
  `show-assets.md`; dated paired-marker paragraph, no `MD_FMT_VERSION` bump.
- Canonical in-document reference is **relative**: `![caption](assets/foo.png)`
  — renders on GitHub when browsing the mirror; the SPA rewrites it to
  `/api/tasks/<ID>/assets/…` at render time.

## Web UX

- Assets panel in the Detail sidebar (sibling of SimilarPanel /
  RelationsPanel): image thumbnails from the byte route, file-icon rows for
  the rest; filename, size, sha8, caption.
- Upload: button + drag-and-drop onto the panel + paste-from-clipboard in the
  detail pane (screenshots are the primary use case).
- Per-asset "copy markdown" emits `![caption](assets/<file>)` for pasting
  into desc/spec; click opens a tiny hand-rolled lightbox (no new deps —
  budget). Delete with confirm; ConflictError surfaced via the existing 409
  path. SSE `asset` events invalidate the task query → live updates for CLI
  writes too.
- Mobile: grid wraps; covered by the mobile Playwright project.

## Testing & rollout

Store/migration tests; sync tests (orphan adoption / clone adoption /
missing→needs-attention / byte-drift import / existential conflicts /
lost+found); kill-point extension to the file-first windows; goldens;
`cli_exec` help + SKILL.md parity; API parity harness; SPA units + Playwright
(upload → thumbnail → delete on a hermetic fixture server); `e2e-loop.sh`
(touches sync/mirror); perf leg untouched except verification.

Phases:
1. Schema v6 + store + CLI + mirror projection + sync (the core, Rust-only).
2. API + SSE + parity.
3. Web panel (grid, upload, lightbox, copy-markdown).
4. Polish: paste-to-attach refinement, caption editing, (later) comment-level
   attachments — the nullable `comment` column can be added in v6 now or in a
   v7 later; thumbnails and OCR/embedding of assets stay out of scope.

## Open decisions → questions on this ticket

File-authoritative confirmation (q-000022 — recommendation now flipped to
file-authoritative); size cap; inline allowlist; comment-level readiness.


## Resolved (2026-09-09, via chat)

q-000022 file-authoritative bytes · q-000023 16 MiB cap · q-000024 images+PDF
inline, SVG never · q-000025 ticket-level only in v1. Implementation tracked
in the phase tickets this one blocks.
