---
id: TCK-k2c1

title: 'Test-suite overhaul (Nov 2026 review)'

status: done
closed: 2026-11-15T22:50:20Z
status_changed: 2026-11-15T22:50:20Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent:

rank:
---

# Description

Umbrella for the findings of the 2026-11-15 in-depth test review (engine, CLI, UI × unit, fuzz, e2e). Children carry the work; each has its own acceptance criteria.

Headline findings:
- cargo-fuzz targets are dead (one does not compile, nothing builds them).
- No real schema-migration matrix; `store/schema.rs` has 0 tests.
- Test harness copy-paste (~24 `Sandbox`, ~17 binary wrappers, 13 Playwright server fixtures) with drifted hermeticity — 16/17 binary-spawning test files never set `HOME`.
- No golden-path journey smoke in Playwright; no release-build (embedded dist) e2e; CLI e2e-loop misses comments/claims/plan/search/purge/two-clone.
- 84 separate integration-test binaries (~30 MB each relinked every run).

Suggested order: dead-check bugs → shared harnesses → migration matrix + FTS helper → help goldens + CLI error matrix → journey smokes → fuzz properties → binary consolidation + de-sleep.

Done when every child is done or canceled.
