---
id: TCK-xbp7

title: 'Flaky: parents open_children order swaps under full-suite runs'

status: done
closed: 2026-11-15T23:36:15Z
status_changed: 2026-11-15T23:36:15Z

theme: quality

release:

created: 2026-11-15T22:30:55Z

blocks: []

related: []

parent:

rank:
---

# Description

## Problem (verified 2026-11-16)

`engine::parents::child_moves_suggest_the_most_advanced_open_status_in_both_directions` (`crates/ticket/tests/engine/parents.rs:190`; the draft's `tests/parents.rs` path predates TCK-q9f7) failed once inside a full `just check`: the `open_children` order came out swapped.

**The product is correct. The test helper is wrong.**
- `ParentFamily::open_children` (`src/store/parents.rs:68`) keeps `children_of`'s order, which is `ORDER BY t.created_at, t.id` (`src/store/parents.rs:254`). That is the `(created_at, id)` order SPEC §4.4 documents (SPEC.md:203, :645).
- The test builds its expectation with `by_id(a, b)` (`tests/engine/parents.rs:57`), which sorts by **id alone**. Its doc comment assumes "children created in the same second". `created_at` has second precision (`src/clock.rs:4`).
- If `family()` (`:65`) creates C1 and C2 on either side of a second boundary, the product order is (C1, C2) whatever the ids are. `by_id` then expects (C2, C1) whenever `C2 < C1`, which happens for half of all random hash ids. The chance is small when idle and larger under full-suite load, which matches the one-off failure and the 5/5 passing reruns.

The same latent flake affects every `by_id`/`c1 < c2` expectation over **creation-ordered** output:
- `:204`: the failing test (`open_children` in `parent_hint`).
- `:338`: `closing_a_parent_with_open_children_warns_with_the_fix_commands` (warning text plus the first child in the fix commands).
- `:513`: `list_rows_carry_the_parent_fields_and_filter_by_parent`. `list_with` with the default `ListQuery` is creation order (`board_order: false`).
- `:543` and `:547–551`: `show_and_links_views_carry_parent_and_children`, the `children:` line and the JSON `children`.

Not affected: `:765` (adoption runs in directory-name order, which is id order, so `by_id` is right there).

## Scope

**In:** the four creation-order expectations above, plus the `by_id` doc comment.
**Out:** product code. The ordering is already correct and documented, so no SPEC change. Other suites already handle same-second ties correctly: `tests/engine/store/themes.rs:541` and `tests/cli/list.rs:111` build the expectation from the rows' `created_at`; `tests/server/api/tasks.rs:585` compares as a set.

## Design

Make creation order deterministic instead of guessing it:
1. In `family()`, call `ticket::clock::advance_for_tests(1)` (TCK-9zgt, thread-local, in-process cores only) after creating C1 and before creating C2. Now C1's `created_at` is strictly below C2's, so the documented order is always (C1, C2).
2. Replace `by_id(&c1, &c2)` at `:204`, `:338`, `:513`, `:543` with `(c1, c2)`. Replace the `if c1 < c2` branch at `:547–551` with `json!([one, two])`.
3. Keep `by_id` for `:765` only, and fix its doc comment: "directory-name (= id) order, used by adoption". If nothing else uses it, inline it there.
4. Coverage for the id tie-break: add one store-level test in `tests/engine/store/` (or next to the parents store tests) that inserts two children with the **same** literal `created_at` (the `INSERT INTO tickets` pattern of `tests/engine/store/open.rs:50`) and asserts `parent_family(..).children` comes out in id order. This keeps the `(created_at, id)` tie-break pinned, with no clock involved.

## Contract impact

None. No goldens, `MD_FMT_VERSION`, SPEC, CI or justfile changes.

## Acceptance criteria

- `rg 'by_id\(' crates/ticket/tests/engine/parents.rs` shows only the adoption test.
- The new same-second store test passes, and fails if `children_of`'s `ORDER BY` drops `t.id`.
- `for i in $(seq 200); do cargo test --test engine parents:: -q || break; done` passes 200/200, run while a second full `cargo test` runs in parallel as load.

## Gates

`cargo test --test engine parents::`, then `just check` and `cargo test --features embeddings`. Perf, Playwright and e2e-loop do not apply (tests only).

## Risks / open points

- `advance_for_tests` moves only the in-process clock. These tests call the `*_with` cores directly, so it applies. The shift is +1 s per call on this thread, and later asserts only compare relative order.
