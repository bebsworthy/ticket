---
id: TCK-47ms

title: Remove the one-shot ticket migrate ids command

status: done
closed: 2026-11-15T00:29:09Z
status_changed: 2026-11-15T00:29:09Z

theme: cli

release:

created: 2026-11-14T18:01:24Z

blocks: []

related: []

parent:

rank:
---

# Description

Every registered project is on hash ids (TCK, WLO, STC, AF, VFX, BRL — 2026-11-14), so the one-shot `ticket migrate ids` (TCK-0128) has done its job. SPEC §6 already says "the command is removable in a later release; the alias table and the id rules are permanent".

## Remove
- `crates/ticket/src/migrate/` (~830 lines) and its dispatch in `main.rs`; the `migrate` noun if `ids` is its only verb.
- `MIGRATING_IDS_MARKER` (`consts.rs`) and the marker refusal in `project/resolution.rs`.
- `crates/ticket/tests/migrate_ids.rs` and migrate-only cases elsewhere (`task_cli.rs`, `import.rs`); the migrated-ticket setup in `spa/e2e/shell.spec.ts` if it shells out to `migrate ids`.
- SPEC §6 `migrate ids` block + the CLI-tree line; mentions in `skill/SKILL.md`, ARCHITECTURE/CONVENTIONS.

## Keep (permanent)
- `ticket_aliases`, `was:` frontmatter, legacy-id resolution on every surface, discussion aliases — old ids in commits, docs and links must keep resolving.
- Schema migrations stay append-only (no schema change here).
- The adoption conflict for a pre-migration legacy directory stays, but its hint must stop pointing at `ticket migrate ids` (say the branch predates the id migration; rename or drop the directory).

## Contract
Removing a CLI command is a frozen-contract change: CLI-tree/help goldens + `MD_FMT_VERSION` in the same diff, SPEC changelog line, CHANGELOG line.

## Done when
`ticket migrate` is gone, legacy ids still resolve (an alias test stays), `just check` + `cargo test --features embeddings` + Playwright green.
