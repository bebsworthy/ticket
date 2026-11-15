# Remove the one-shot `ticket migrate ids` command

## Problem

`ticket migrate ids` (TCK-0128) converted sequential ids (`PRJ-0042`) to hash ids (`PRJ-k3v9`). Every registered project has been converted (TCK, WLO, STC, AF, VFX, BRL, as of 2026-11-14). The command, its ~830-line module, its database half, the in-flight marker and its tests are now dead weight. SPEC §6 already says the command can be removed while the aliases and id rules stay permanent. Removal must not weaken legacy-id resolution: old ids in commits, docs, links and unmerged branches must keep resolving.

## Scope

**Remove**: the command, its module, its migrate-only store/ids/sync helpers, the `MIGRATING-IDS` marker refusal, the migrate-only tests, and the doc mentions.

**Keep (permanent, untouched in behavior):**
- `ticket_aliases` (schema v12) and `Store::{resolve_ticket_id, alias_target, record_alias}` (`store/aliases.rs:77-124`): resolution on every surface (CLI, API, SPA alias route).
- the `was:` frontmatter line and its adoption path (`mirror/import.rs`, a `was:` line records an alias), the ` · was <id>` show segment, and JSON `was`.
- discussion aliases (`discussion_aliases`, the schema-13 backfill in `store/discussion.rs:761,781` using `discussion::derive_id`, which is a different function from `migrate::derive_id`).
- the adoption conflict for a pre-migration legacy directory (a new hint, below), `ids::is_legacy_id`, and the legacy-id shape rules.
- `list --sort num` (hidden alias of `created`).
- the schema history in `store/schema.rs` (append-only; no schema change).

Nothing permanent depends on `crate::migrate`. Its only callers are `main.rs:170-173` and `tests/migrate_ids.rs:409` (`migrate::derive_id`). So the module is deleted, not moved.

## Change list

Rust (`crates/ticket/src/`):
1. `migrate/mod.rs`: delete the file and directory. `lib.rs:37`: drop `pub mod migrate;`.
2. `cli/mod.rs:318-322`: drop the `Migrate` variant. Drop `MigrateCommand` (`:358-379`). `migrate` has no other verb, so the whole noun goes.
3. `main.rs:170-173`: drop the dispatch arm.
4. `consts.rs:60-63`: drop `MIGRATING_IDS_MARKER`.
5. `project/resolution.rs:266-285`: drop `ensure_not_migrating` and its two calls (`:202`, `:254`). **Pre-flight before merging:** confirm that no registered project has `.ticket/MIGRATING-IDS` (`for p in <registry paths>; do ls "$p/.ticket/MIGRATING-IDS"; done`). Without the guard, an interrupted migration would open half-migrated. The user's six projects are believed complete; check rather than assume.
6. `store/aliases.rs`: delete the migration half. That is `IdMigrationReport` (`:63-70`), `ticket_ids_by_num` (`:125`), `backup_into` (`:138`), `list_aliases` (`:104`; its only non-migrate user is one assertion in `tests/import.rs:1172`, so either keep it for that or rewrite the assertion as `alias_target(..).is_none()`; prefer the rewrite), `migrate_ticket_ids` (`:160-200`), `table_exists` / `migrate_tx` / `run_rekey` / `rewrite_mentions_tx` (`:204-395`). Rewrite the module doc (`:1-12`) to describe the alias table only ("written by adoption of a `was:` line; historically by `ticket migrate ids`, TCK-0128, removed in TCK-47ms").
7. `ids.rs:213-226`: delete `migration_stream` (migrate-only).
8. `sync/mod.rs:212-~251`: delete `audit_attention` (migrate-only; `pub`, so the compiler won't flag it).
9. **Adoption hint**, `mirror/import.rs:2176-2180`. Today it reads ``{dir_id} was migrated to {new}; this directory predates the migration — run `ticket migrate ids` ``. New wording:
   `` {dir_id} was migrated to {new}; this directory predates the id migration (a branch from before it was merged) — copy any edits worth keeping into {new}, then delete this directory ``
   The conflict itself is unchanged (files preserved, never adopted).
10. Doc comments: `mirror/import.rs:113-116` ("a conflict pointing at `ticket migrate ids`" → "a conflict"), `mirror/board.rs:15-16` (drop "(and by `ticket migrate ids`)"), `model/mod.rs:70`, `store/schema.rs:277` (past tense: "`ticket migrate ids` wrote (TCK-0128, since removed)"; comment only, DDL untouched).
11. `skill/SKILL.md:85`: drop `ticket migrate ids` from the command tree. Keep `:17` ("a pre-migration id like PRJ-0042 still resolves").

Tests (`crates/ticket/tests/`):
12. `migrate_ids.rs` (729 lines, 11 tests): delete the file. All of its tests exercise the migration run (map pinning, dry run, dirty-tree/audit refusal, marker resume, cross-project rewrite, backup, re-anchor on growth). Its permanent assertions (show ` · was`, JSON `was`, resolution after migration) are already covered by `task_cli.rs::legacy_ids_resolve_on_every_cli_surface` (`:740`), `import.rs::adoption_records_the_was_line_as_an_alias` (`:1107`), `api.rs:1698+` (the alias matrix) and the `show-full.md` / `show-family.md` goldens.
13. `task_cli.rs:620-735`: `migrated_world()` shells out to `migrate ids` (`:723`). Rewrite it to build the same world through the permanent path: write hash-id directories (`TST-<suffix>-…`) whose `ticket.md` carries `was: TST-0001` … `TST-0003`, then `ticket sync`. That uses adoption, which records the aliases. Pick fixed suffixes so the `old → new` map is a constant. No git needed. Its two users (`:740`, `:894`) keep their assertions unchanged.
14. `import.rs:1196-1216`: update the doc comment and replace `reason.contains("ticket migrate ids")` (`:1214`) with an assertion on the new hint ("predates the id migration" and "delete this directory"). Rewrite `:1172` if `list_aliases` goes (item 6).
15. `cli_exec.rs`: no `migrate` entry exists in `every_named_subcommand_help_succeeds`. Add a negative test: `ticket migrate ids` exits 2 (clap: unrecognized subcommand) and root `--help` does not contain `migrate`.

SPA / scripts:
16. `spa/e2e/shell.spec.ts:43-90`: the `beforeAll` runs `git init` plus `cli(["migrate","ids"])` to get a migrated `SHL-0042`. Replace that with a hash-id directory `SHL-<fixed suffix>-Legacy_ticket` whose `ticket.md` has `was: SHL-0042`, plus `cli(["sync"])`. Set `migrated` to the fixed id (the git setup can go if nothing else needs it). The alias-route test (`:229-235`) is unchanged. Update the comments in `spa/e2e/ids.ts:11` and `spa/e2e/palette.spec.ts:18`. No SPA source change, so no `spa/dist` rebuild.
17. `scripts/e2e-loop.sh:281-284`: delete the "migrate ids --dry-run reports … already migrated" step. Optionally replace it with a legacy-alias resolution step.

Docs:
18. SPEC §6: drop the tree line (`:606`). Retitle "Hash ids and `migrate ids` (TCK-0128):" (`:647`) to "Hash ids and legacy ids (TCK-0128):", keep the resolution bullet (`:649`), and replace the `migrate ids` bullet (`:650`) with one sentence: "The one-shot `ticket migrate ids` that converted projects was removed in TCK-47ms; aliases and `was:` are permanent." §5.2.1: `:360` (drop "(and `ticket migrate ids`)") and `:464` (the new hint text). Add a SPEC changelog entry at the top (next 0.9.x).
19. ARCHITECTURE: `:31` (drop `migrate/` from the cores box) and `:130` (drop the table row). CONVENTIONS `:179`: the "re-key `plan_items.ticket_id`" rule is migrate-specific, so delete it or generalize it to "any code that re-keys ticket ids".
20. CHANGELOG: "Removed `ticket migrate ids` (all projects migrated); legacy ids keep resolving." The historical CHANGELOG entries stay.

## Contract impact

- **CLI tree:** a visible top-level command disappears, so root `--help` bytes change. This is a frozen-contract change (AGENTS.md, SPEC §6).
- **Goldens / `MD_FMT_VERSION`** (currently 9, `render/mod.rs:146`): no golden file pins the root help or the CLI tree today. `tests/golden/` holds only command-output goldens, none of which mention `migrate`. `cli_exec.rs` checks help with `contains`, and `cli_tree.rs:854` only asserts that `merge-file` is hidden. So a plain removal moves no golden bytes, and `scripts/check-goldens.sh` (golden ⇒ version) would not require a bump. The ticket and AGENTS.md ask for the co-change anyway, so see q-hp6pgn1. **Draft:** add `tests/golden/root-help.txt` (pinned by a new `render_golden.rs`/`cli_tree.rs` case against `Cli::command().render_help()`) in the same diff, so the removal is a visible golden move, and bump `MD_FMT_VERSION` to 10.
- **Markdown output format:** unchanged apart from the adoption-conflict reason text (a free-text conflict reason; not golden-pinned, but it is user-visible and goes in the SPEC §5.2.1 text).
- **Schema:** none. **JSON envelope / exit codes:** none (`ticket migrate …` becomes a clap usage error, exit 2).
- **HTTP API / SPA:** none.

## Test plan

- `cargo test` and `cargo test --features embeddings`: the rewritten `migrated_world` tests pass unchanged, and the alias/`was:` tests in `import.rs`, `api.rs`, `resolve.rs:537+`, `task_store.rs:131-148` and `common/mod.rs:260` stay green.
- New: `ticket migrate ids` → exit 2, and root help has no `migrate` (plus the root-help golden, if ratified).
- `import.rs::adoption_refuses_a_pre_migration_directory_of_a_migrated_ticket` asserts the new hint.
- `just e2e`: `shell.spec.ts` alias-route test green with the adoption-built fixture.
- `scripts/e2e-loop.sh` green without the migrate step.
- `scripts/check-goldens.sh` green; `grep -rn "migrate ids\|MIGRATING_IDS\|migrate::" crates spa/e2e scripts docs/SPEC.md docs/ARCHITECTURE.md docs/CONVENTIONS.md` returns only historical/changelog mentions.

## Done criteria

- `ticket migrate` is gone from the binary, help, SKILL.md, SPEC §6 and ARCHITECTURE. No `crate::migrate`, `MIGRATING_IDS_MARKER`, `migrate_ticket_ids`, `migration_stream` or `audit_attention` remains.
- Legacy ids still resolve on every surface (CLI, API, SPA alias route), and `was:` adoption still records aliases. Covered by tests that no longer depend on the migrate command.
- The pre-migration-directory conflict carries the new hint.
- The golden/`MD_FMT_VERSION` co-change is handled as ratified. SPEC changelog plus a CHANGELOG line in the same commit.
- `just check`, `cargo test --features embeddings` and `just e2e` green. Commit `feat(TCK-47ms): Remove the one-shot ticket migrate ids command`.
