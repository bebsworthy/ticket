---
id: TCK-r5p0

title: 'Unit tests for the large untested engine modules (pure deciders first)'

status: done
closed: 2026-11-15T19:01:39Z
status_changed: 2026-11-15T19:01:39Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem

The size and zero-test counts in the draft check out. These modules have no `#[test]` at all:

| Module | Lines |
|---|---|
| `mirror/mod.rs` | 2524 |
| `store/tickets.rs` | 2223 |
| `task/mod.rs` | 1938 |
| `sync/mod.rs` | 1859 |
| `sync/resolve.rs` | 864 |
| `store/discussion.rs` | 818 |
| `mirror/checkout.rs` | 621 |
| `mirror/duplicates.rs` | 349 |
| `project/config.rs` | 389 |
| `project/registry.rs` | 336 |
| `project/resolution.rs` | 492 |
| `project/git_driver.rs` | 151 |
| `task/order.rs` | 497 |

`mirror/import.rs` has 4 tests.

Many of the gaps the draft listed are already covered, or are not pure functions:

- **R1/R2 are already unit-tested** in `mirror/import.rs`: `:2618`, `:2666`, `:2720` (R2 `history_verdict` subset/diverge/superset) and `:2764`. `history_verdict` lives in `mirror/import.rs:1050`, not `sync/resolve.rs`.
- **The plan-claim race exists**: `plan.rs:516 eight_processes_racing_one_stream_claim_have_exactly_one_winner`, `plan.rs:769 racing_next_stream_claims…`, and the ticket-claim race in `claim.rs`.
- **The id redraw on a row collision exists**: `tests/ids.rs:106 a_colliding_draw_is_redrawn`. Concurrent `num` uniqueness is covered at `task_store.rs:166`.
- **`parse_order_input` is called directly** at `board_order_cli.rs:297`. Its error cases are at `:279`.
- **Config validators are called directly** in `tests/project.rs`, with 14 references to `validate_shortcode`, `task_dir_inside_root` and the others. The registry round-trip is at `project.rs:920`.
- **§10 contention is unit-tested** in `mirror/git.rs` (index contention ×2) and `mirror/lock.rs:569` (ENOLCK).
- **`mirror/duplicates.rs` is not pure**: `carriers` reads the store and the filesystem. `sync/resolve.rs` is mostly I/O. Its pure helpers are pinned in `tests/resolve.rs:212`.

The real, verified gaps are untested branches in store-free functions:

1. **`store/tickets.rs:1277 draw_ticket_id`** takes injectable `vacant` and `draw` closures, but none of these branches is tested:
   - an all-digit suffix is rejected;
   - an alias collision (`old_id` or `new_id`) is rejected;
   - a `vacant` result of `Conflict` triggers a redraw, while any other error propagates;
   - the suffix widens by one character every `ID_DRAW_WIDEN_EVERY = 8` rejects;
   - after `ID_DRAW_ATTEMPTS = 32` draws it gives up with `Conflict` ("could not allocate…").
2. **Redraw under contention.** Two handles with the same `with_id_seed` racing on one database draw the same first id. The second `BEGIN IMMEDIATE` must see the row and redraw. This is untested.
3. **`mirror/import.rs:955 decide_drifted_file` steps 1–3**, which are not R1:
   - a parse or validation error wins even with no row;
   - no row naming the file is a conflict;
   - a DB revision moved since every recorded row is a conflict;
   - a row recording `base_revision` authorises the import;
   - a clean edit yields `ImportSpecMd` with the canonicalised text.
4. **`decide_ticket_unit` (`:1239`)**: a `ticket.md` parse error truncates the records to one (`:1250`).
5. **`history_verdict`**: an actor-only difference is `Fine` (comment at `:1051`, TCK-0137). The `:2720` test does not cover it.
6. **`task/mod.rs:1679 parse_position`**: none of its 8 branches is referenced in any test (`top`, `bottom`, unknown word, non-object, ≠1 key, non-string id, blank id, unknown key).
7. **`mirror/checkout.rs:540 touched_after`**: the slack boundary (`MOVE_MTIME_SLACK_SECS`), unparsable `generated_at` (→ true), and a pre-epoch mtime.
8. **`sync/mod.rs` pure helpers**: `file_verdicts` (`:1450`, an unlisted file reads `Missing`), `report_scope` (`:942`) and `uncounted_conflicts` (`:953`).

## Scope

**In:** items 1–8, as in-source `#[cfg(test)] mod tests` beside each function. Item 2 goes in `tests/task_store.rs`, next to `concurrent_creates_produce_no_duplicate_ids`.

**Out:**
- The plan-claim race (exists).
- Config/registry and `parse_order_input` (covered by direct calls).
- Duplicates detection (store-bound; covered by `duplicate_ids.rs`).
- Integration-level §10 contention.
- Moving existing integration tests in-source. That is churn, not coverage.

## Design

- **Item 1.** A `draw` closure over a `Cell<usize>` that returns scripted u64s, so the suffix shape can be controlled with `ids::draw_suffix`. `vacant` closures return `Ok`, `Conflict`, or `Io`. The tests run on an in-memory `Connection` migrated with `schema::migrate`. Table-driven: `(scripted draws, planted rows/aliases, vacant behaviour) → Ok(expected id) | Err(kind)`. Assert the widening from the length of the returned suffix.
- **Item 2.** `Store::open` once, then two threads, each with `Store::open(root).with_id_seed(7)` × 10 creates behind a `Barrier`. All 20 ids are distinct and both threads succeed.
- **Items 3–5.** Extend the existing `mod tests` at `import.rs:2580`, which already has `ticket()`, `row()` and `prior()` builders, with a `#[test] fn steps_1_to_3_matrix()` table.
- **Items 6–8.** Small table tests. For `touched_after`, use `filetime`-free metadata: write a file, read its mtime, and pass `generated_at` strings computed relative to it.

## Contract impact

None. Tests only.

## Acceptance criteria

- Every branch listed in items 1–8 has a named table row or test.
- `git grep -n 'cfg(test)' crates/ticket/src/store/tickets.rs crates/ticket/src/task/mod.rs crates/ticket/src/mirror/checkout.rs crates/ticket/src/sync/mod.rs` matches in each file.
- The same-seed contention test passes 50× in a row: `cargo test --test task_store same_seed -- --test-threads=1`, in a loop.

## Gates

`just check` and `cargo test --features embeddings`. The perf leg is not needed (no hot-path change).

## Risks / open points

- **The item-2 race does not depend on timing.** Both handles draw the same seeded stream, so whichever handle commits second always meets the first one's id and must redraw, whatever the interleaving. The `Barrier` only adds real lock contention on `BEGIN IMMEDIATE`. Twenty distinct ids prove the redraw. Check that `with_id_seed` really gives each handle its own identical stream. If the stream is shared through the database, use two seeds whose first draws are known to collide.
- **Overlap with TCK-p9cs.** Avoid adding in-source tests that duplicate integration ones.
