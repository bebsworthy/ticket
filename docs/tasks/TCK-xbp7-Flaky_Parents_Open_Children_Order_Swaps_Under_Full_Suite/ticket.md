---
id: TCK-xbp7

title: 'Flaky: parents open_children order swaps under full-suite runs'

status: backlog
closed:
status_changed: 2026-11-15T22:30:55Z

theme: quality

release:

created: 2026-11-15T22:30:55Z

blocks: []

related: []

parent:

rank: 6029312
---

# Description

## Problem
`crates/ticket/tests/parents.rs::child_moves_suggest_the_most_advanced_open_status_in_both_directions` failed once inside a full `just check` run (during TCK-4mks, whose diff touched only `spa/`): the `open_children` order came out swapped. `cargo test --test parents` then passed 5 out of 5.

## Likely cause
`open_children`, or the test's expectation, depends on an order with ties, for example two children created in the same second with random hash ids. SPEC orders children by `(created_at, id)`, so same-second rows tie-break on random ids.

## Fix
- Find where `open_children` is ordered.
- Then either assert the documented order (sort the expectation the same way) or make the creation order deterministic in the test (`advance_for_tests`, TCK-9zgt).
- If the product order is not the documented `(created_at, id)` order, fix the product.

## Acceptance
The test passes 200 out of 200 runs in a loop, and the ordering rule it relies on is the one SPEC documents.
