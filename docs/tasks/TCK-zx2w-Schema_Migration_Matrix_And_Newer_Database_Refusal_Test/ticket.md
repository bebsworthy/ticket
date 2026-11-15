---
id: TCK-zx2w

title: Schema migration matrix and newer-database refusal test

status: done
closed: 2026-11-15T18:26:58Z
status_changed: 2026-11-15T18:26:58Z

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

- `crates/ticket/src/store/schema.rs` is 531 lines and has no `#[cfg(test)]`. The chain has 18 steps (`migrations()` at `:122`). Six of them carry data effects:
  - v2: FTS backfill through `fts::backfill_v2`.
  - v5: rank backfill.
  - v6: counter seed.
  - v8: `UPDATE … status_changed_at`.
  - v13: `discussion::backfill_v13`, which re-keys legacy ids and synthesises events.
  - v18: the `fts_rows` backfill.
- Today every "upgrade" test fakes an old database. It builds a current one and then `DROP`s tables and columns:
  - `fts_store.rs:176-191` regresses to v1.
  - `status_changed.rs:417-431` regresses to v7.
  - `store.rs:169-193` regresses to v9, twice.
  - `discussion_sync.rs:841-853` regresses to v12 (the draft missed this one).
  - `plan.rs:741-747` regresses to v16 (also missed).

  Each `DROP COLUMN` list has to be hand-extended for every new `ALTER … ADD COLUMN`. v16's six columns already appear in four lists. None of these tests ever starts from a genuine prefix state.
- This class of bug is real. `store/fts.rs:276-281` records that a post hook broke once a later migration added a column (TCK-0041). A prefix matrix catches that automatically.
- The refusal at `schema.rs:509-519` is untested. No test or source file outside `schema.rs` mentions "does not match this build". That branch fires when `user_version` ends somewhere other than `STORAGE_SCHEMA_VERSION`, for example a database written by a newer build.
- The literal `18` is hard-coded in 15 places:
  - `store.rs:108,111,143,162,191,380`
  - `fts_store.rs:125,198,217`
  - `status_changed.rs:435`
  - `project.rs:722`
  - `discussion_sync.rs:863`
  - `plan.rs:757` (missed by the draft)
  - `project_cli.rs:38`, which checks the CLI output `"schema 18"` (missed by the draft)

  The message at `store.rs:144` also lists v1 through v18 by hand. The test name `fts_store.rs:123 fresh_database_is_schema_v9…` is stale.

## Scope

**In:**
- A prefix migration matrix.
- A refusal test.
- A test-support constructor for genuine old databases.
- Replacing the DROP-based regressions and the literal `18`s.

**Out:** changing migration SQL. Migrations are append-only. FTS checks in other suites belong to TCK-4c29.

## Design

1. **Refactor `migrate`, keeping its behaviour.** Split it into `fn apply_steps(conn, steps: &[Migration]) -> Result<u32, TicketError>`, which holds the existing loop with the `BEGIN IMMEDIATE` re-check, followed by the version check. `migrate` becomes `apply_steps(conn, migrations())` plus that check.
2. **Test support.** Add `#[doc(hidden)] pub fn ticket::store::testing::create_at_version(project_root: &Path, version: u32) -> Result<(), TicketError>`. It creates `.ticket/ticket.db` and applies `migrations()[..version]`, with WAL and FKs on as `Store::open` sets them. This is the only way integration tests may build an old database.
3. **The matrix, in-source in `schema.rs` (`mod tests`).** For each `n in 0..migrations().len()`:
   - Open an in-memory connection and call `apply_steps(&migrations()[..n])`.
   - Call `seed(conn, n)`. It inserts raw rows valid at schema `n`: an open ticket, a closed ticket and a soft-deleted ticket, each with a title, description and spec. For `n < 13` it also inserts a legacy `c-000001` comment and a `q-000001` question with one suggestion. For `n >= 6` it adds an asset row, for `n >= 9` a parent edge, and for `n >= 17` a plan stream. Columns that exist at `n` are set the way that version's write path set them.
   - Run `migrate` and check:
     - **(a)** `SELECT type,name,tbl_name,sql FROM sqlite_master ORDER BY 1,2` equals the same query on a database migrated from 0.
     - **(b)** Per-step promises, applied only when `n` is below the step: v2, the non-deleted tickets are searchable and the tombstone is not; v5, `card_rank` equals the zero-padded `(num+1)*65536` on open rows and is NULL on closed rows; v6, the `asset` counter exists; v8, `status_changed_at` equals `COALESCE(closed_at, modified_at)`; v13, the comment and question ids are hash ids, `discussion_aliases` maps the legacy ids, and every entity has an `*.add` event; v18, every `fts` rowid has an `fts_rows` owner. Row counts and titles survive at every `n`.
     - **(c)** The live FTS rows equal a `rebuild_fts` of a copy. Use TCK-4c29's core comparison if it has landed. Otherwise compare the `fts` dump before and after `DELETE` plus rebuild.

   A migration 19 is picked up automatically by (a), (c) and the survival checks. Only its own data promise needs a new (b) line.
4. **Non-prefix state.** Keep the pre-release case from `store.rs:169` where v9 already had `mirror_parents`, as an in-source test: apply up to 9, `CREATE TABLE mirror_parents`, then migrate. It must be a no-op.
5. **Refusal tests.**
   - In-source: a blank DB with `PRAGMA user_version = STORAGE_SCHEMA_VERSION + 1` makes `migrate` return `ErrorKind::Storage`. The message contains `format!("database schema version ({}) does not match this build's storage schema version ({})", V+1, V)`. Check also that `sqlite_master` is still empty, so no DDL ran.
   - Integration in `tests/store.rs`: `Store::open` on such a project returns the same error.
6. **Delete or convert the fakes.**
   - Delete `fts_store.rs` `migration_step_2_…` and the `status_changed.rs` v7 test, because the matrix (b) covers them. Keep the "backfill does not re-run on reopen" assertion from `fts_store.rs:209-224` as a standalone test on a current DB.
   - Rework `discussion_sync.rs upgraded_project()` and `plan.rs:735` onto `create_at_version` plus raw seed rows.
   - Delete `store.rs` `v9_without_mirror_parents…`, which step 4 replaces.
7. **Literals.** Replace them with `ticket::consts::STORAGE_SCHEMA_VERSION`. `project_cli.rs:38` uses `format!("schema {STORAGE_SCHEMA_VERSION}")`. Rename `fts_store.rs:123` to `fresh_database_is_current_with_an_empty_fts_table`. Keep exactly one pin: an in-source `assert_eq!(STORAGE_SCHEMA_VERSION, 18)` next to `assert_eq!(migrations().last().version, STORAGE_SCHEMA_VERSION)`. Bump it in the same commit as each migration.

## Contract impact

None. There is no schema change and no CLI or golden change. `store::testing` is `#[doc(hidden)]` library surface, not CLI. `STORAGE_SCHEMA_VERSION` is untouched.

## Acceptance criteria

- `cargo test --lib store::schema` runs the matrix for every prefix 0..18.
- Locally appending a no-op migration 19 (`CREATE TABLE IF NOT EXISTS t19(x)`, with the constant bumped and the pin updated) passes the matrix without touching it. Do not commit this check.
- The refusal test asserts the error kind and the message.
- `git grep -nE '\b18\b' crates/ticket/tests | grep -i schema` is empty. Exactly one literal pin remains, in `schema.rs`.
- `git grep -n 'DROP COLUMN' crates/ticket/tests` is empty.

## Gates

`just check` and `cargo test --features embeddings`. `scripts/e2e-loop.sh` runs because `discussion_sync` touches the mirror catch-up.

## Risks / open points

- **Seed realism.** The seeds are hand-written per version range. Keep them small and inline the column lists, so that a wrong seed fails loudly at INSERT.
- **`backfill_v13`** has to run on raw legacy rows only. Seed discussion rows only for `n < 13`.
- **Overlap with TCK-p9cs.** p9cs must not separately prune these fakes.
