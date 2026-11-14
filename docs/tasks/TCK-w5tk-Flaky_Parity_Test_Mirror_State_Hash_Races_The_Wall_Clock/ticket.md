---
id: TCK-w5tk
was: TCK-0070

title: 'Flaky parity test — mirror_state hash races the wall clock'

status: done
closed: 2026-08-28T18:22:52Z
status_changed: 2026-08-28T18:22:52Z

theme:

release:

created: 2026-08-28T13:26:59Z

blocks: []

related: []

parent:

rank:
---

# Description

Surfaced during the TCK-7zth verification pass (P0 wave, 2026-08-28): `parity::cli_and_api_produce_identical_worlds` failed once with a `mirror_state` hash mismatch for one `ticket.md`, then passed on rerun and in the final full-suite run.

**Root cause**: mirror file content embeds `modified:` timestamps. The test's "modulo timestamps" normalization applies to the dumped row values but **not** to the content hashes recorded in `mirror_state` — so when the CLI world and the API world straddle a second boundary while writing the same ticket, the recorded hashes diverge even though the logical state matches.

**Fix direction**: normalize (or exempt) the mirror-content hashes the same way the row values are normalized, or freeze the clock in that test.

**Fix must not**: weaken the parity guarantee — the hash comparison should still catch real CLI/API drift. TCK-7zth's diff (SPA-only) was provably not the cause.
