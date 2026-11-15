---
id: TCK-5cra

title: Failing theme commands still write the one-time themes pre-flight

status: todo
closed:
status_changed: 2026-11-15T23:06:39Z

theme: cli

release:

created: 2026-11-15T19:44:47Z

blocks: []

related: [TCK-qhck]

parent:

rank: 65536
---

# Description

## Problem
Found by TCK-qhck's "nothing written" snapshots. The first `theme` command in a project runs a one-time pre-flight, even when the command itself fails (e.g. an invalid `theme add`). It exports the seed themes to `_themes/*.toml` and inserts rows into `mirror_themes` / `mirror_state`. The same kind of lazy pre-flight happens for the bootstrap marker.

## Decision needed
Should a command that fails validation be allowed to perform lazy pre-flight writes?
- If not: validate the arguments before the pre-flight, or roll the pre-flight back on failure.
- If so: document the exemption in SPEC (§5 or §10), and drop the setup workaround in `tests/cli_errors.rs` (one successful `theme add` before the error rows).

## Acceptance
Either:
- a failing `theme add` leaves the DB dump and mirror tree byte-identical, and the workaround is removed; or
- SPEC states the exemption.


## Decision (2026-11-16, user)
A failing command has no side effects. Validate the arguments (and anything else that can fail cheaply) before the themes pre-flight runs, or roll the pre-flight back on failure. Remove the setup workaround from `tests/cli/errors.rs` (formerly `tests/cli_errors.rs`): the "nothing written" snapshots must hold on the very first, failing `theme` command. Also check the other lazy pre-flights, such as the bootstrap marker, for the same issue.
