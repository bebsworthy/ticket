# Make ticket adoption linear in the number of tickets

## Problem

A fresh-database adopt-all (`ticket sync` on an empty `.ticket/ticket.db`
over an existing task dir: a new clone, a `TICKET_WORKTREE=local`
worktree, a rebuilt DB) is quadratic in the task-dir size. ADR 0003
(§ "Adoption is quadratic") measured 0.3 s at 140 tickets, 2.8 s at
1,000 and **95 s at 10,000** (release), against 2.1 s for a clean sync of
the same 10k. Every ordinary mutation's regeneration pays the same two
per-ticket scans once, which is cheap at 140 tickets but measurable at 10k.

## Root cause

Adoption is a per-ticket loop: `sync::adopt_new_dirs`
(`crates/ticket/src/sync/mod.rs:1259`) → `mirror::import::adopt_dir`
(`crates/ticket/src/mirror/import.rs:2127`) →
`mirror::regenerate_ticket_forced` (`crates/ticket/src/mirror/mod.rs:1206`)
→ `regenerate_ticket_impl`, plus `assets::reconcile_ticket` →
`locate_ticket`. Each iteration does O(N) work in two places:

1. **`Store::mirror_states_with_prefix` cannot use the primary key**
   (`crates/ticket/src/store/mirror_state.rs:100-104`):
   `WHERE substr(path, 1, length(?1)) = ?1` is not sargable, so every call
   is a full scan of `mirror_state` (≈3 rows per ticket, 30k rows at 10k).
   Per adopted ticket it runs at least 3 times: the "no recorded state"
   check (`sync/mod.rs:1273-1279`), regeneration (`mirror/mod.rs:1323`),
   and `locate_ticket` (`mirror/mod.rs:323`) from
   `assets::reconcile_ticket` (`mirror/assets.rs:49`). 26% of samples in
   the ADR profile. The same predicate is in `mirror_paths_with_prefix`
   (`:51`), `mirror_delete_prefix` (`:65`), `mirror_rename_prefix`
   (`:90`) and `rename_prefix_tx` (`:285`).
2. **`scan_owned_dirs` lists the whole task dir per ticket**
   (`crates/ticket/src/mirror/mod.rs:2084-2117`): a full `read_dir` of the
   10k-entry task dir to find the `<ID>-*` names of one id. Regeneration
   always runs it (TCK-0103 duplicate guard, `mirror/mod.rs:1315`), as do
   `locate_ticket`'s fallback (`:329`), `locate_tickets`' fallback
   (`:387`), `purge_ticket` (`:2042`), `ensure_no_owned_dir` (`:2131`)
   and `duplicates::duplicate_of` (`mirror/duplicates.rs:249`). 37% of
   samples.

Smaller per-ticket costs on the same loop: `adopt_dir` re-reads and folds
`_purged.log` for every directory (`mirror/import.rs:2156`, and
`finish_adoption` again per pending ticket, `:~2424`).

Adjacent, same class (clean sync, not adopt-all): `locate_tickets`
(`mirror/mod.rs:358-399`) groups rows by directory once, then for **each
id filters every directory group** (`by_dir.iter().filter(...)`, `:375`):
O(tickets × dirs) string compares. On a fresh DB the id list is empty so
adopt-all does not hit it, but it sits in the 10k clean audit that ADR
0003 measured at 2.12 s against a 2 s budget.

The sync pass already holds the mirror lock for its whole duration
(`sync/mod.rs:470`; the lock is reentrant, `mirror/lock.rs:28`), and so
does the checkout auto-adopt (`mirror/checkout.rs:338`), so a directory
listing taken once under that lock stays valid for the pass, except for
the renames and creations the pass itself performs.

## Proposed change

1. **Range-filter the prefix queries** (`store/mirror_state.rs`). Add a
   private helper `prefix_upper_bound(prefix) -> Option<String>` (strip
   trailing chars that cannot be incremented, then bump the last char to
   its next valid scalar, skipping the surrogate gap). The query becomes
   `WHERE path >= ?1 AND path < ?2 AND substr(path, 1, length(?1)) = ?1`.
   Keep the `substr` predicate as an exactness belt, which is cheap once the
   range has narrowed the rows. When there is no upper bound, use
   `path >= ?1` alone. This uses the existing `TEXT PRIMARY KEY` autoindex
   (`sqlite_autoindex_mirror_state_1`, BINARY collation = byte order =
   Rust `str` order). Apply it to all five prefix statements. Every real
   prefix ends in ASCII (`-`, `/`, or a full path), so the bound is
   always the simple one in practice. Keep the module doc's `LIKE` warning
   and extend it with the range rationale.
2. **One task-dir listing per pass.** Introduce a `DirIndex` (id →
   sorted `<ID>-*` names, built with the same `dir_ticket_id` rule
   `duplicate_ids` already uses, `mirror/duplicates.rs:199`) from one
   `read_dir`. Thread it as an optional parameter:
   `adopt_new_dirs` builds it once → `adopt_dir(…, &mut DirIndex)` →
   `regenerate_ticket_impl(…, Option<&mut DirIndex>)` replaces its
   `scan_owned_dirs` call with an index lookup, and **updates the index
   when it renames or creates that ticket's directory**. Each adopted id is
   distinct, so another ticket's entry is never invalidated.
   `assets::reconcile_ticket` gets the located dir from the regen report
   (or the index) instead of re-locating. The single-ticket mutation path
   keeps calling `scan_owned_dirs` (one `read_dir` per mutation is fine,
   and TCK-0103 requires the scan). `locate_tickets`' per-id fallback
   uses one `DirIndex` instead of `scan_owned_dirs` per miss.
3. **Lift per-pass reads.** Read `purged_ids` once in `adopt_new_dirs` and
   pass it to `adopt_dir` / `finish_adoption`.
4. **`locate_tickets` grouping** (adjacent, small): key the groups by
   ticket id (`dir_ticket_id` of the top-level directory name) and look
   each id up directly. The semantics are the same as today: an id has no
   `-`, so `<ID>-` prefix matching and `dir_ticket_id` agree.

No behavior changes. Adoption outcomes, conflict records, notes, the
written bytes and the order are identical. Only the complexity changes.

## Contract impact

- SPEC: none (§5 behavior unchanged; §10 perf section gains the new
  budget line if budgets are listed there, otherwise none).
- CLI tree / help / markdown output / goldens / `MD_FMT_VERSION`: none.
- Schema: none. No migration and no new index: the PK autoindex serves
  the range. `STORAGE_SCHEMA_VERSION` is unchanged.
- CHANGELOG: one line ("fresh-database adoption is now linear: 10k
  tickets in N s, was 95 s").

## Test plan

- **Unit (store):** `mirror_states_with_prefix` / `mirror_delete_prefix`
  / `mirror_rename_prefix` return exactly the rows today's `substr` form
  returns, over a table seeded with near-miss neighbours:
  `…/PRJ-k3v9-A/…` vs `…/PRJ-k3v9x-B/…`, `…/PRJ-k3v9.x`, slug `_`
  characters (the `LIKE` trap), a non-ASCII slug, and a prefix ending in
  a non-ASCII char. `prefix_upper_bound` edge cases: ASCII, a multi-byte
  last char, the char before the surrogate gap (U+D7FF), and U+10FFFF
  (strip → shorter bound or `None`).
- **Plan probe:** extend `perf_probe_plans` (`tests/perf.rs:403`) to
  assert the prefix query's `EXPLAIN QUERY PLAN` is a `SEARCH … USING
  INDEX sqlite_autoindex_mirror_state_1 (path>? AND path<?)`, not a
  `SCAN`.
- **Regression (existing):** the adoption suites stay green unchanged:
  `checkout.rs`, `shared_state_sync.rs`, `kill_points.rs`, duplicate-id
  tests (TCK-0103: a second `<ID>-*` dir discovered mid-pass still
  conflicts), adoption with rename onto the canonical slug, purged-id
  adoption conflicts (TCK-0132), parent/link pending edges (TCK-0116).
  Add one adoption test where a ticket's directory is renamed during the
  pass, followed by a ticket whose id sorts after it, to pin the
  `DirIndex` update.
- **Perf budget:** new `perf_adopt_all_under_budget` in `tests/perf.rs`.
  It copies the materialized 10k fixture's task dir into a second project
  (same shortcode, fresh DB, hermetic HOME/registry), runs `ticket sync`,
  and asserts exit 0, 10,000 adopted, and `ADOPT = 10 s` through
  `assert_budget`. Note the file's convention asserts at the ±3× ceiling,
  so this fails at 30 s. That catches the quadratic (95 s), and the
  measured number is printed for the CHANGELOG. It runs in the serial
  perf leg and leaves the shared fixture untouched.
- Re-measure the existing `perf_sync_clean_audit_under_budget` before
  and after step 4 and record both.

## Done criteria

- 10k adopt-all (release, `perf_adopt_all_under_budget`) measured ≤ 10 s
  and the test is green; the clean-sync budget is no worse.
- No `substr(path…)`-only predicate remains in `store/mirror_state.rs`;
  the plan probe shows index SEARCH.
- `scan_owned_dirs` is not called per ticket inside `adopt_new_dirs` or
  `locate_tickets`.
- `just check`, `cargo test --features embeddings`, the perf leg
  (`cargo test --release perf_ -- --ignored --test-threads=1`) and
  `scripts/e2e-loop.sh` (sync/mirror behavior) are green.
- CHANGELOG line in the same commit: `feat(TCK-stcf): Make ticket adoption
  linear in the number of tickets`.
