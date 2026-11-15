---
id: TCK-4c29

title: 'assert_fts_consistent helper on every write path (import, adopt, sync, replay, kill points)'

status: done
closed: 2026-11-15T18:47:16Z
status_changed: 2026-11-15T18:47:16Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem

Only the store-level suite checks that the FTS index equals a rebuild:

- `tests/fts_store.rs:296 index_rows_match_renderable_content_after_every_mutation`
- `:511 rebuild_fts_is_equivalent_to_incremental_and_idempotent`
- `:716 the_fts_row_map_tracks_every_index_row`, which is the `fts_rows` map check from TCK-stcf. It is inline SQL, not a reusable helper.

Write paths that reach FTS from outside direct store calls get at most a spot search, or nothing:

- import has spot checks only: `tests/import.rs:774` (`search_fts` at `:783,789`) and `:978`.
- assets: `assets.rs:606,615`.
- adoption (`store/tickets.rs:1427 adopt_ticket_tx` → reindex at `:1523`), used by `sync` and the fresh-db bootstrap: no FTS check. The draft's "TCK-stcf `fts_rows`" adoption check does not exist. `fresh_db.rs:571` tests directory renames, not the index.
- discussion replay (`store/discussion.rs:335 apply_fold_tx` → `:348`), `sync --keep-file`, kill-point healing, two-clone pulls: no FTS check.

FTS maintenance is spread over about 15 `reindex_ticket_in_tx` / `remove_ticket_rows_in_tx` call sites, in `store/tickets.rs`, `assets.rs` and `discussion.rs`. A write that skips one of them only shows up as stale search results.

## Scope

**In:**
- One reusable consistency check.
- Calling it at the end of the write-path suites.

**Out:**
- Changes to FTS code.
- The schema-migration FTS check. That is TCK-zx2w's (c), which reuses this ticket's core function.

## Design

1. **Core check, in the library.** Add `#[doc(hidden)] pub fn Store::fts_consistency(&self) -> Result<FtsConsistency, TicketError>` in `src/store/fts.rs`, where all FTS SQL lives (AGENTS.md: SQL stays in `store/`). It runs in one read transaction and computes:
   - `unmapped`: `fts` rows with no matching `fts_rows` owner. Reuse the SQL from `fts_store.rs:722-728`.
   - `dangling`: `fts_rows` entries with no `fts` row.
   - `missing` / `extra`: a row-set diff between the live `fts_rows()` dump and the expected rows. The expected rows come from re-chunking every non-deleted ticket in memory through the same `doc_in_tx` and chunking helpers `reindex_in_tx` uses, without writing anything. This avoids a scratch copy (`VACUUM INTO` and reopen), so it is cheap and needs no tempdir.
   - Deleted tickets must contribute no rows.

   `FtsConsistency { unmapped: i64, dangling: i64, missing: Vec<FtsRow>, extra: Vec<FtsRow> }` has `is_consistent()`.

   zx2w's matrix calls this function in-source.
2. **Test helper.** `tests/common/fts.rs` provides:
   - `assert_fts_consistent(store: &Store)`, which panics with the four fields rendered when the index is inconsistent.
   - `assert_fts_consistent_at(root: &Path)`, which opens `Store::open(root)`. This form is for binary-driven suites that have no store in hand.

   Both are exported from `common/mod.rs`. Until TCK-bwvx lands, suites without `mod common;` add it. No `#[path]` hacks.
3. **Call sites.** The helper goes at the end of every test that writes through import, adoption, replay, resolve, or heal, after its last mutation. For two-clone tests it runs on both clones.

   | Suite | Write paths exercised |
   |---|---|
   | `sync.rs` | sync, conflicts, `--keep-file` / `--keep-db` |
   | `import.rs` | hand-edit import |
   | `discussion_sync.rs` | replay, v13 catch-up |
   | `kill_points.rs` | heal after SIGKILL (`_at`) |
   | `fresh_db.rs` | adoption bootstrap (`_at`) |
   | `shared_state_sync.rs` | pulls; both clones |
   | `mirror.rs` | regeneration plus import |
   | `assets.rs` | asset add/import/keep-file (missed by the draft) |
   | `duplicate_ids.rs` | re-id of duplicates (missed by the draft) |
   | `checkout.rs` | checkout import (missed by the draft) |
   | `resolve.rs` | `apply_keep_file` / `apply_keep_db` (missed by the draft) |
   | `history_log.rs` | pulls (missed by the draft) |
   | `board_rank.rs` | pulls (missed by the draft) |

   Tests that deliberately corrupt FTS, such as the `fts_store` wipe tests, do not call it. Replace the inline map check in `fts_store.rs:716` with the helper.

## Contract impact

None. `fts_consistency` is a `#[doc(hidden)]` library method. There is no CLI, golden, SPEC or CI change.

## Acceptance criteria

- `Store::fts_consistency` and `common::fts` exist. In-source unit tests in `store/fts.rs` show it reports:
  - `missing` after `DELETE FROM fts WHERE …`
  - `extra` after a raw `INSERT INTO fts`
  - `dangling` after a raw `DELETE FROM fts` that leaves `fts_rows`
- Every suite in the table calls the helper. `git grep -c assert_fts_consistent crates/ticket/tests` is at least 1 per listed file.
- Two mutation checks, run locally and not committed. Record which tests failed in a ticket comment.
  1. Comment out the reindex in `adopt_ticket_tx` (`store/tickets.rs:1523`). At least one test in `fresh_db.rs` or `sync.rs` fails.
  2. Comment out the reindex in `apply_fold_tx` (`discussion.rs:348`). At least one test in `discussion_sync.rs` fails.
- `cargo test` wall time grows by no more than 3 s. The baseline is 174 s on the 12-core dev machine.

## Gates

`just check`, `cargo test --features embeddings`, and `scripts/e2e-loop.sh`, because sync and mirror suites are touched.

## Risks / open points

- **Expected-row computation.** It must chunk exactly the way the live index does: title, desc, spec, comments, questions and assets. Reuse the private helpers and do not duplicate them. A mismatch there would be a false failure in every suite. Tests of the core check itself guard against that.
- **Ordering with TCK-bwvx.** If bwvx lands first, expose the check as `Sandbox::assert_fts_consistent()` as well.
- **Ordering with TCK-zx2w.** If zx2w lands first, it uses its own inline dump comparison. Swap it to `fts_consistency` here.
