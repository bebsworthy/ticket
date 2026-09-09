# Assets phase 1 — Rust core: schema, store, CLI, mirror/sync

Design of record: TCK-0085 (file-authoritative bytes, metadata-only DB rows;
decisions resolved 2026-09-09: 16 MiB cap, ticket-level only in v1). This
phase must land alone and green before TCK-0087 (API) and TCK-0088 (web).

## Steps

1. **consts.rs** — `STORAGE_SCHEMA_VERSION` 5 → 6; `ASSET_MAX_BYTES` (16 MiB),
   `ASSET_FILENAME_MAX_BYTES` (80); counters name `"asset"`.
2. **store/schema.rs** — append V6 migration: `assets` table + partial index
   (DDL in TCK-0085 §Storage). Test: upgrade a v5 fixture DB; append-only
   guard (no edits to V1–V5 entries) stays green.
3. **model** — `Asset` struct (serde), mirroring the row.
4. **store/assets.rs** (ALL SQL here): `insert_in_tx` (counter allocation in
   the existing `BEGIN IMMEDIATE` block), `list_live_by_ticket`, `get`,
   `soft_delete`; purge-cascade test. FTS: `reindex_ticket_in_tx` gains
   `source='asset'` rows (filename + caption); `remove_ticket_rows_in_tx`
   covers them.
5. **hashes.rs** — fold a digest over sorted `(id, filename, sha256)` of live
   assets into the composite revision; contributes nothing when the set is
   empty (no churn of existing tickets). Fixture tests.
6. **crates/ticket/src/assets.rs** — `cmd_*` wrappers + `*_with` cores
   (comments.rs pattern):
   - `add_with`: input = path or `-` (stdin, `read_stdin_bytes` + `take(cap+1)`
     so oversized input fails cleanly); sniff mime by magic bytes
     (png/jpeg/gif/webp/pdf — hand-rolled matcher, no new dep) else
     `application/octet-stream`; sanitize filename (basename, strip
     separators/control chars, ≤80 B, `-2` collision suffix within live
     assets); **file-first write** — temp + rename into
     `<task_dir>/assets/<name>` BEFORE the row transaction commits, then tx
     (insert + FTS + revision), then `mirror_state` record.
   - `list_with`, `get_with` (resolve mirror path; `-o <file>` required;
     refuse binary to a TTY), `remove_with` (soft delete + file removal +
     mirror_state row drop).
7. **CLI** — `AssetCommand {Add, List, Get, Remove}` + `TaskIdCommand::Asset`
   in `cli/mod.rs`; dispatch arm in `main.rs::run_task`. Same-diff contract
   co-changes: `src/skill/SKILL.md` command list, `tests/skill.rs` pin,
   `tests/cli_exec.rs` help assertions.
8. **render/mod.rs** — `## Assets` section in `ticket_show`, rendered ONLY
   when live assets exist (existing goldens stay byte-identical); dated
   paired-marker paragraph beside `MD_FMT_VERSION` (no version bump, per
   TCK-0013/0016/0041/0064 precedent); new golden `show-assets.md` + fixture;
   `asset list` renderer.
9. **mirror/** — `classify_mirror_file` learns `<dir>/assets/<name>`; extra-dir
   audit exempts `assets/`; `import.rs`: byte drift → auto-import (new
   sha/size/mime; id + caption preserved; CLI metadata edits merge, disjoint
   fields); `adopt_dir` imports orphan/unregistered files (fresh clone =
   every asset adopts); file present + row soft-deleted and row live + file
   missing are the existential conflicts — `--keep-file`/`--keep-db` resolve
   with lost+found archiving; missing file + live row → audit `missing`
   (feeds exit 2) with hint "git checkout <path> | asset remove". The writer
   NEVER fabricates asset bytes (no `repair` recreation).
10. **sync + tests** — audit/report lines for assets; `tests/kill_points.rs`:
    poison hooks at (file renamed, tx not committed) and (tx committed,
    mirror_state not recorded) + a foreign-process crasher; next `sync` heals
    all. `scripts/e2e-loop.sh`: add asset → fresh clone world → `sync`
    adopts → `show` lists it.
11. **Docs** — SPEC §5 (storage/mirror: assets dir, file-authoritative
    exception), §6 (new commands), §10 (sha integrity); CHANGELOG line. Same
    commit.

## Gates (definition of done)

`just check` green (goldens pair rule satisfied by the dated paragraph);
`cargo test --features embeddings`; `cargo test --release perf_ -- --ignored
--test-threads=1` once (show/list/sync hot paths touched);
`scripts/e2e-loop.sh` green. Commit: `feat(TCK-0086): …`.


## As-built deviations (2026-09-09)

- **No revision digest** (the plan's hashes.rs step): `hashes.rs` is
  untouched. The house rule — comments/questions/links never move the
  revision, and TCK-0080 explicitly avoided churn to protect
  `embedded_revision` — wins. The file-authoritative reconcile does not
  need it (asset drift is path-local via mirror_state); TCK-0087 adds an
  asset *watcher fingerprint* (the link-fingerprint precedent) instead.
- The v6 DDL is `IF NOT EXISTS` throughout (idempotent over partial-state
  databases — the v1-regression migration test re-runs it).
- `asset remove` drops the exact `mirror_state` row; directory renames
  REMAP asset state rows to the new prefix (`mirror_rename_prefix`)
  instead of letting the stale sweep drop them.
- The sync audit classifies asset rows per ticket (`assets:` array in the
  sync JSON is additive); byte drift / missing file count toward the
  ticket's conflict state, so exit-2 gating sees them.
- **Perf gate catch:** the first reconcile wiring ran per-ticket store
  queries inside `ticket sync` — 105 s on the 10k fixture (budget 2 s /
  ceiling 6 s). Rebuilt as one whole-table read + the shared
  `locate_tickets` map (`mirror::assets::reconcile_one`): 2.74 s, within
  ceiling. TCK-0031's lesson, re-learned and recorded.
