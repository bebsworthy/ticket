---
id: TCK-5cra

title: 'Failing commands write nothing (theme export, pre-flight bookkeeping)'

status: done
closed: 2026-11-16T00:06:09Z
status_changed: 2026-11-16T00:06:09Z

theme: cli

release:

created: 2026-11-15T19:44:47Z

blocks: []

related: [TCK-qhck]

parent:

rank:
---

# Description

## Decision (2026-11-16, user)
A failing command has no side effects. Validate the arguments (and anything else that can fail cheaply) before the themes pre-flight runs, or roll the pre-flight back on failure. Remove the setup workaround from `tests/cli/errors.rs` (formerly `tests/cli_errors.rs`): the "nothing written" snapshots must hold on the very first, failing `theme` command. Also check the other lazy pre-flights, such as the bootstrap marker, for the same issue.

"Failing" means an `ok:false` envelope: exit 1, or the exit-2 refusals.

## Problem: audit of lazy writes (verified 2026-11-16 by hermetic probes and by reading the code)

| # | Write | Where | On a failing command? | Verdict |
|---|---|---|---|---|
| 1 | Seed-theme export: `_themes/*.toml`, plus `mirror_state` and `mirror_themes` rows | `theme/mod.rs:96,140,163` run `themes::pass(All)` before the store op; `mirror/themes.rs:446` `Write`, which calls `:529` | Yes. Probed: the first `theme add '!!!'` and `theme rename nope` write 9 files and 18 rows | **Violates** |
| 1b | Same export from `sync --keep-file/--keep-db` when nothing matches | `sync/mod.rs:436-446` repair, imports and themes pass (`:1089`); the spec is matched only at `:492-508` | Yes (probed) | **Violates** |
| 2 | `bootstrap.adopted` marker | `mirror/checkout.rs:292-297`, reached through `mirror/mod.rs:1214` (`import_pass`) and `task/mod.rs:172` (`task new`) | Yes (probed: `task KITE-zzzz move done`, `task new --parent KITE-zzzz`) | **Violates** |
| 3 | First-sight fingerprint (`git.reconciled`, `git.checked`, `task_dir.mtime_ns`) | `checkout.rs:311-317` | Yes, the first failing mutation in a git repo (probed) | **Violates** |
| 4 | `task_dir.mtime_ns` refresh with nothing adopted | `checkout.rs:389-393` | Yes, the most common case: any create or rename moves the dir mtime after that command's own pre-flight, so the **next** command writes it even when it fails (probed: self-link, stale `expect_revision`) | **Violates** |
| 5 | HEAD-move bookkeeping: pause record `:340-344`, pause delete `:352`, reconciled `:365-369` | `checkout.rs` | Yes | Bookkeeping **violates**; the imports beside it fall under (7) |
| 6 | Unadopted-backlog refusal | `checkout.rs:287-290` | Writes nothing | OK |
| 7 | Imports of external changes: adoptions, HEAD-move imports, target hand edit, asset reconcile, theme Add/Update/Remove | `checkout.rs:354-359,389`, `mirror/mod.rs:1231-1255`, `mirror/themes.rs:409-490` | Only when such a change is pending | **Open question** (see below) |
| 8 | `.ticket/` + `ticket.db` creation, schema migration and seeds on open | `store/mod.rs:388,399,164`, `store/seeds.rs:32` | Every command, reads included | Exempt (storage open, not a command effect); document it |
| 9 | Mirror lock holder lines | `mirror/lock.rs:326` | Every mutation | Exempt (lock; SPEC §10 already calls them informational) |
| 10 | Registry | `project/commands.rs:193,307,321,754,820` | Validation always runs first; `Registry::at` (`registry.rs:91`) only reads | OK |
| 11 | `.gitattributes` / `.gitignore` blocks, merge driver | `project/commands.rs:443-451`, called only by `init` (`:197,:329`) after validation | No lazy path | OK. A mid-setup I/O failure leaves a state a re-run recovers from (`:149`); that is an I/O failure, not validation |

Gap in the test: `tests/cli/errors.rs` snapshots through `common::api::dump_db`, which masks **every** `mirror_meta` value (`tests/common/api.rs:279`) and every timestamp. So rows 3–5 are invisible today, and only `.mutating()` rows are snapshotted at all (60 of 76).

## Scope

**In:** rows 1–5 and the errors-test gap. **Out:** row 7, unless the question is answered "no". Rows 8–9 are documented exemptions.

## Design

1. **Deferred pre-flight bookkeeping (rows 2–5).** `Store` gains `pending_meta: RefCell<Vec<(String, Option<String>)>>`.
   - `preflight_gated` queues its `mirror_meta` writes there (`mirror_meta_defer`) instead of writing them, and clears the queue when it starts.
   - Turn `finish_tx` (`store/tickets.rs:1839`, 44 call sites) into a `Store` method that flushes the queue inside the committing transaction, and clears it on rollback.
   - A command that fails before its first write transaction drops the queue. The next command redoes the cheap check. The crash-before-record path already does this (kill-point row 8).
   - `watch_tick` (SSE) and `record_reconciled` flush immediately.
2. **Themes (rows 1, 1b).**
   - Split the pure checks out of `Store::theme_add` (`store/themes.rs:131-170`: name, slug derivation and rules, color) into `validate_new_theme(&NewTheme) -> Result<ValidTheme, TicketError>`. `add_with` calls it before the lock and before the pass.
   - Add a read-only `themes::pending_slug(resolved, slug)`: does `plan()` hold a non-quiet action for this slug?
   - If nothing is pending for the slug: `rename_with`/`delete_with` answer NotFound, and `add_with` answers the collision Conflict, **before** the pass. Error text and details stay identical: reuse the store's error builders through read-only `Store` helpers. The store op still re-checks.
   - `sync`: run `resolve_keep_spec`, `refuse_duplicate_spec` and the both-flags check before the repair (`sync/mod.rs:436`). Match the spec against the read-only `audit_with` conflict set first. No match means the same NotFound, with nothing written. The authoritative match after the imports stays.
3. **Test** (`tests/cli/errors.rs`).
   - Drop `theme add Setup` (`:85-88`) and the doc paragraph at `:49-54`.
   - End `Setup` with a directory-creating `task new`, so pending bookkeeping (row 4) exists for every row.
   - Snapshot with a raw dump (a new `common::api::dump_db_raw` with no masking: same world before and after). Snapshot **every** row.
   - Add `a_failing_first_command_writes_nothing`: a fresh `git init` + `ticket init` world per case (`theme add '!!!'`, `theme rename nope`, `task KITE-zzzz move done`, `task new X --parent KITE-zzzz`, `sync --keep-file nope.md`). Raw snapshot before equals after.
   - Engine tests in `tests/engine/commands/theme.rs`: a pulled `_themes/x.toml` lets `theme rename x` succeed (the pending path), and a success still exports the seeds.

## Contract impact

- No CLI, help, markdown or golden change, and no `MD_FMT_VERSION` bump: the error texts are unchanged.
- SPEC 0.9.16:
  - §10 gets a bullet "Failing commands write nothing", with the exemptions (rows 8, 9, and 7 per the answer).
  - §5.2.1 TCK-gchx paragraph: "a mutation's pre-flight sets it lazily" becomes "a **successful** mutation…".
  - Changelog entry. A CHANGELOG line.

## Acceptance criteria

- Every errors-table row and every `a_failing_first_command_writes_nothing` case leaves the raw DB dump, the file list and the mirror tree byte-identical.
- `rg 'theme", "add", "Setup' tests/cli/errors.rs` finds nothing.
- `cargo test --test engine commands::theme::` and `cargo test --test cli errors::` pass.

## Gates

`just check`, `cargo test --features embeddings`, the perf leg (the pre-flight is on the hot path: `perf_` HEAD-move check, `show`, clean sync), and `scripts/e2e-loop.sh` (mirror/sync behavior).

## Risks / open points

- **Question filed (row 7).** A failing command whose outcome depends on a pending import of the very ticket or theme it names, for example `task X move` on a tombstone that a hand edit restores. The failure is judged against the imported state. **Default: exempt.** The import may land, and SPEC §10 says so. The alternative, rolling back imports including mirror files, has no clean file-side rollback.
- Flushing inside `finish_tx` ties bookkeeping to the first write transaction. Imports inside the pre-flight flush it early, which matches today's order.
- The server's shared `Store` may hold the queue of a failed request. It is harmless, because each pre-flight clears it first.
- Coordinate with TCK-se8t, which also changes `preflight_gated` and `watch_tick`.
