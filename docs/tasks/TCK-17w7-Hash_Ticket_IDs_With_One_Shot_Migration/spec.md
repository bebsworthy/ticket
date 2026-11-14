## Goal

Replace per-checkout sequential ids (`TCK-0x6j`, `counters.ticket`), which collide across clones and branches, with short random hash ids (`TCK-k3v9`), and convert every registered project once with `ticket migrate ids`. Old ids keep resolving forever. This lands first: TCK-1qtv..0137 build on hash ids.

## Decisions (settled, not reopened)

- Format `<SHORTCODE>-` + lowercase Crockford base32 (`0-9a-hjkmnp-tv-z`), at least 4 chars, longer as the project grows (birthday bound). New ids are random; migrated ids are derived from `(shortcode, old id)`.
- A permanent append-only alias table (old→new), mirrored as a `was: TCK-0x6j` frontmatter line. Old ids resolve on every surface. Commit messages, CHANGELOG and `docs/` are not rewritten.
- `ticket migrate ids` runs over every registered project. It backs up `.ticket/`, refuses a dirty tree and makes one commit per repo. It can be removed in a later release.
- `num` ordering becomes `created_at`. No `config.toml` knobs. SPEC, CHANGELOG, goldens and `MD_FMT_VERSION` change in the same commit.

## Design

**ID rules: a new `crates/ticket/src/ids.rs`, permanent and pure**
- `suffix_len(n)` returns the smallest `L ≥ 4` with `n² / (2·32^L) ≤ 0.25`, where `n` is the project's row count (tombstones included) + 1. That gives L=4 up to 724 tickets, 5 up to 4096, 6 up to 23170. The constant goes in `consts.rs` (`ID_BIRTHDAY_BUDGET`).
- An **all-digit suffix is never issued.** `<SC>-<digits>` is reserved for legacy ids, so an alias can never shadow a live id. Base32 draws a digit 10/32 of the time, so ≈1% of 4-char draws are redrawn.
- `canonical(raw)` splits at the last `-`. The prefix is upper-cased and the suffix lower-cased, so `tck-K3V9` becomes `TCK-k3v9` and `tck-0042` becomes `TCK-0x6j`. There is no Crockford `i/l/o` folding.
- `is_hash_id(sc, id)` checks for a Crockford suffix of length ≥4 with at least one letter. `is_legacy_id(sc, id)` checks for `\d{4,}` (the old `format_ticket_id` shape). Every shape parser accepts both.
- Parsing a dir name (`<ID>-<slug>`): `slug_for` emits `[A-Za-z0-9_]` only, and shortcodes are uppercase, so the id ends at the first `-`-bounded segment after `<SC>-` that matches either suffix shape.

**Allocation** (`store/tickets.rs::create_ticket_tx`)
- Draw 8 bytes with `SELECT randomblob(8)` inside the existing `BEGIN IMMEDIATE`. That keeps SQL in the store and adds no new dependency. Encode them as base32 and take `suffix_len(n)` chars.
- Reject the draw and retry when the suffix is all digits, the id already exists in `tickets`, or `vacant(&id)` fails (`ensure_no_owned_dir`: a `<ID>-*` dir exists). After 8 rejects, add one char. After 32 attempts, fail with Conflict.
- `num` stays, because the column is NOT NULL and destructive DDL is forbidden. It becomes a **local, non-identity** insertion sequence from `counters.ticket`. Its only remaining reader is `rank::initial(num)` (TCK-an1q retires that). It is never parsed out of an id again.
- The TCK-1pj7 floor goes away: `highest_dir_number` / `dir_ticket_number` stop feeding `create_ticket_floored`, and only the `vacant` guard stays.
- Tests need determinism: `#[doc(hidden)] pub fn Store::with_id_seed(u64)` swaps `randomblob` for a seeded splitmix64. There is no env var.

**Alias resolution**
- `Store::resolve_ticket_id(raw) -> String` runs `canonical()`. If the id is in `tickets.id`, it returns it. Otherwise it looks the id up in `ticket_aliases.old_id` and returns `new_id`. Otherwise it returns the canonical form, so the normal NotFound message stays.
- It is called once at the top of every core that takes a ticket id:
  - `task/mod.rs`: `show_with`, `update_with`, `move_with`/`move_positioned_with`, `edit_with`, `content_with`, `delete_with`, `restore_with`, `link_with` (the OTHER-ID too), `links_with`, `chain_with`, `list_with` (`--parent`), `new_with_parent`.
  - `task/order.rs`: `order_set_with` ids and `position {after|before}`.
  - `brief.rs::brief_with`, plus the cores in `comments.rs`, `questions.rs`, `assets.rs`, `embed/similar.rs` and `sync/resolve.rs` (`<ID>:` keep targets).
  - Import values for `parent:`, `blocks:` and `related:`.
- `server/api.rs` handlers call the same cores, so the API gets this for free. The response always carries the canonical id.
- `task/order.rs::parse_order_input` currently `to_ascii_uppercase()`s tokens. It switches to `canonical()`, and `looks_like_id` accepts both shapes. The same applies to `mirror/board.rs::plausible_id` and `store/links.rs::shortcode_prefix` (which strips trailing digits and needs `rsplit_once('-')` instead).

**`was:` line**
- `render_ticket_md_with_parent` writes `was: <OLD>` right after `id:`, only when an alias exists.
- It is not revision-covered.
- On import it is DB-owned: a hand edit or removal is ignored and regeneration restores it.
- On adoption (fresh clone) the alias row is recorded. If the value is not legacy-shaped for this shortcode, or is already aliased to a different id, that is a conflict.
- Adopting a legacy-shaped dir whose id is already an alias is a conflict: "TCK-0x6j was migrated to TCK-k3v9; this directory predates the migration — run `ticket migrate ids`".

**Ordering**
- Every `ORDER BY num` and `num` tie-break becomes `created_at, id`. The places:
  - `store/tickets.rs`: `TicketOrder::Num`/`ClosedRecent` around lines 229–237, plus 694, 833 (the board-position subquery uses row values `(created_at,id) <=`), 908 and 1624.
  - `store/parents.rs:218`, `store/themes.rs:258`, `server/events.rs:1518`.
- `list --sort num` becomes `--sort created`. `num` is kept as a hidden `PossibleValue` alias.

**Migration algorithm** (new `crates/ticket/src/migrate/`, the removable part)
1. **Select projects.** Take every `Registry::load_default().entries()` project. There is no per-project run (the global `--project` flag is refused for `migrate ids`): cross-project mentions are rewritten in one pass, and a later run for another project would find the first one already migrated and never rewrite its mentions. Group them by `git rev-parse --show-toplevel` (no git means a standalone project). A missing path is skipped with a note.
2. **Preflight**, nothing written yet. A project is already migrated when no `tickets.id` is legacy-shaped and no legacy `<SC>-NNNN-*` dir remains. It is refused (skipped with a reason, overall exit 1) when:
   - `git status --porcelain` shows tracked changes, or untracked paths under the task dir;
   - the `sync_with` audit is not clean (drift, conflicts, missing/extra, TCK-m1gx duplicates);
   - or `.ticket/ticket.db.pre-ids-*` exists alongside a migrated DB (that case is a resume, step 6).
3. **Map.** Build the map of **every** selected project before anything is written (step 5 needs all of them for cross-project mentions). Per project, process old ids in `num` order. `h = sha256("ticket-id-v1\0{sc}\0{old}")`, base32-encoded (51 chars). The suffix is the first `suffix_len(n)` chars, extended one char at a time while it is all digits or collides with an id already assigned in this run. The same ticket set always yields the same map, which covers re-runs and two clones.
4. **Back up.** `VACUUM INTO '.ticket/ticket.db.pre-ids-<YYYYMMDDTHHMMSSZ>'`. That is a consistent WAL snapshot, a new store fn, and the `/.ticket/*.db*` ignore covers it. For a non-git project, also copy the task dir to `.ticket/tasks.pre-ids-<utc>/`. Then write the marker `.ticket/MIGRATING-IDS` (backup path + map). While the marker exists, `project/resolution.rs::resolve_with_mode` refuses every other command with Conflict, exit 1, "ID migration in progress — run `ticket migrate ids`".
5. **DB, as ONE transaction** (`store/aliases.rs::migrate_ticket_ids`): `BEGIN IMMEDIATE; PRAGMA defer_foreign_keys=ON` (FKs lack `ON UPDATE CASCADE`). For each pair:
   - Re-key `tickets.id`, `blocks.blocker/blocked` and `related.a/b`, re-normalizing `a<b` by delete+insert.
   - Re-key `parents.child/parent`, `mirror_parents.ticket/parent`, `comments.ticket`, `questions.ticket` and `assets.ticket`.
   - Re-key `embeddings`/`embeddings_state.ticket` if those lazily created tables exist.
   - Rewrite `mirror_state.path` prefixes from `<rel_task>/<old>-` to `<rel_task>/<new>-` (an in-tx form of `mirror_rename_prefix`).
   - Insert into `ticket_aliases`.

   Then **rewrite mentions** in every ticket, tombstones included: `title`, `description`, `spec`, `comments.text` and `src_text`, `questions.question` and `answer_text`, `suggestions.text`, and `assets.caption`. Comments are handled by rewriting `src_text` first and then running the existing `reanchor_in_tx(old_doc, new_doc)`, so the exact phase re-finds every quote even when L≥5 shifts columns. Next, `recompute_hashes` (the id is revision-covered, so every revision moves; `modified_at` is **kept**) and `fts::reindex_ticket_in_tx`. Finally COMMIT, which is where the FKs are checked.
   - **Matching rule.** A token `<SC>-<D>` is rewritten only when `<SC>` is the shortcode of a project in this run, exactly (case-sensitive), and `D` is a maximal digit run. The char before it must be absent or not `[A-Za-z0-9-]`. The char after must be absent or not `[A-Za-z0-9]`, so `-` is allowed and the path mention `TCK-0x6j-Slug/` becomes the new dir name. `<SC>-<D>` must also be a key of that project's map. Code spans are included. Unregistered shortcodes, `tck-0042`, `TCK-42` and bare numbers are left alone.
6. **Files** (resumable, driven from `ticket_aliases`):
   - For each alias with a `<old>-<slug>` dir and no `<new>-*` dir, run `rename_dir` (a plain rename since TCK-f1th, which lands first; make it `pub(crate)`) to `<new>-<slug>`. Assets move with the dir.
   - Then run `regenerate_ticket_forced` for every ticket. That writes `ticket.md`/`spec.md`/`questions.md` and applies the slug renames that rewritten titles cause. Then regenerate `_board.md`.
   - Re-run the audit. If it is clean, delete the marker; otherwise exit 2 and keep it.
7. **Commit**, per repo, through TCK-f1th's `mirror::git::run` (index.lock retry): `git add -A -- <task_dir>…` for that repo's projects, then `git commit -m "chore: migrate ticket ids to hash ids (TCK, KITE)"`, with a per-project count in the body. If the commit fails, the error is reported (exit 1); the migration itself stands.

A re-run is a no-op for done projects. After a crash it resumes at step 6: the DB is migrated, the marker is present, and the dirty-tree check is waived for paths under the task dir.

**CLI.** `ticket migrate ids [--dry-run]`. The dry run prints the step 2–3 verdicts, lengths, mapping heads and mention counts, and writes nothing. Output is a table: project · tickets · length · status (migrated|already|skipped: reason) · mentions · backup · commit. `--json` returns `{projects:[…]}`.

## Files and functions to change

- New: `ids.rs`, `store/aliases.rs`, `migrate/mod.rs`. Wiring: `lib.rs`, `cli/mod.rs` (`Commands::Migrate`, `--sort created`, `e.g. PRJ-k3v9` help strings at lines 198/222/474/733), `main.rs::run`.
- `store/tickets.rs`: `create_ticket_tx`, `adopt_ticket_tx` (`num` = counter+1, not from the id), `format_ticket_id` (legacy-only; keep for the parser), and the order sites listed above.
- `store/schema.rs` (v12) and `consts.rs`.
- `mirror/mod.rs`: `render_ticket_md_with_parent`, `dir_ticket_number`, `highest_dir_number`, `rename_dir`.
- `mirror/import.rs`: `parse_ticket_md` gets a `was` field under `deny_unknown_fields`. `id_number`/`adopt_dir` change their identity check to "hash shape, or a legacy shape not aliased".
- `mirror/duplicates.rs`: `duplicate_ids` takes both shapes. `next_free_id` becomes a freshly drawn id.
- `sync/mod.rs`: `ticket_dir_id` and the `adoption_hint` shape. `mirror/board.rs::plausible_id`, `task/order.rs`, `store/links.rs::shortcode_prefix`.
- `server/api.rs::row_matches_text` (TCK-q7v7): a needle of `[0-9a-z]` (optional `#`) matches inside the suffix, and digits also match the `was` number.
- `render/mod.rs`: the show meta line gains ` · was TCK-0x6j`. JSON rows/show gain `was` (string|null). `num` stays in JSON, unread.
- `skill/SKILL.md`: the id example.
- SPA:
  - `lib/router.svelte.ts` (`QUALIFIED_ID`, `aliasId`), `lib/paletteJump.ts` (`jumpIdFor`: hash shape is canonical-cased, digits keep the padding and the server resolves the alias), `lib/boardFilters.ts::textMatches`, `components/RelationsPanel.svelte:377`.
  - `components/NewTicketComposer.svelte:83` (it upper-cases ids).
  - `lib/boardModel.ts:109/117` and `lib/history.ts:333/341` (`num` → `created_at`, then `id`).
  - `routes/Detail`: `replaceState` to the canonical id when it was reached by an alias.
  - `api/types.ts` gains `was`. Rebuild `dist` with `just spa`.

## Schema migration (v12, append-only; `STORAGE_SCHEMA_VERSION` 11 → 12)

```sql
CREATE TABLE IF NOT EXISTS ticket_aliases (old_id TEXT PRIMARY KEY, new_id TEXT NOT NULL, migrated_at TEXT NOT NULL);
CREATE UNIQUE INDEX IF NOT EXISTS idx_ticket_aliases_new ON ticket_aliases(new_id);
CREATE INDEX IF NOT EXISTS idx_tickets_created ON tickets(created_at, id);
```

There is no FK on `new_id`: aliases outlive a purge, and an alias whose target was purged answers NotFound with the canonical id. `idx_tickets_num` is orphaned, not dropped.

## Contract changes

- **SPEC:**
  - §4.1 `id` row: the format, length rule, digit reservation, case rule, alias resolution, and `num` as a local sequence.
  - §5.2: the layout example `PRJ-k3v9-…` and the `was:` line.
  - §5.2.1: TCK-1pj7 loses the floor sentence and the bootstrap shape takes both shapes. TCK-m1gx's `<NEXT>` becomes a fresh id. Adoption gains the `was:`/legacy rules.
  - §6: the tree gains `ticket migrate ids [--dry-run]` and `--sort board|created`. The board-order text changes `num` → `created_at`, and the output sketch changes.
  - §7: list order becomes `created_at ASC`, plus alias-resolving routes and the `q` rule.
  - §10: the counter bullet.
  - Changelog: 0.8. CHANGELOG.md gets a line.
- **Markdown:** fixture ids become hash ids (revisions re-pin), and the show line gains `was`. `MD_FMT_VERSION` 4 → 5, with the paired paragraph in `render/mod.rs`. All 23 goldens in `tests/golden/` re-pin.

## Test plan (hermetic: `HOME`/`TICKET_REGISTRY`/`TICKET_EMBED_MODELS_DIR` exported first, cwd a tempdir, `TICKET_WORKTREE` removed)

- New `tests/ids.rs`:
  - `suffix_len` thresholds; no all-digit suffix across 100k seeded draws; canonical case; dir-name parse matrix (both shapes, `-` in shortcode, digit-leading slugs).
  - Collision retry, using a seed that is forced to collide.
- New `tests/migrate_ids.rs`. Each test starts from a git-init tempdir holding a legacy mirror (`TST-0001-…` dirs, adopted by `ticket sync`).
  - It checks the map against a pinned vector, that a re-run is a no-op, and that two clones produce equal maps.
  - It asserts that every ID-keyed table is re-keyed (`PRAGMA foreign_key_check` empty), `related` a<b, FTS finds the new id, comments are re-anchored with `drifted=0` when L=5, and `modified_at` is unchanged.
  - Matching-rule cases, `was:` lines, the one commit, the dirty-tree refusal, the audit-not-clean refusal, `--dry-run` writing nothing, and the marker blocking other commands.
  - Crash resume: a poison hook between steps 5 and 6, in the `tests/kill_points.rs` style.
- An alias matrix in `tests/task_cli.rs`: every per-ticket subcommand, plus `link`, `--parent`, `order set`, `next`, `brief` and `similar`, works with the legacy id. The API mirror goes in `tests/api.rs`, and `tests/parity.rs` must stay green.
- Updates:
  - `tests/fresh_db.rs` and `tests/duplicate_ids.rs` (new shapes; floor removed).
  - `tests/common/mod.rs`, which moves to `Store::with_id_seed`.
  - `tests/perf.rs`: `list` at 10k, ordered by `created_at`.
  - SPA vitest for router, paletteJump and boardFilters; the Playwright specs that hard-code `-000N` ids.
  - `scripts/e2e-loop.sh`.

## Step order

1. `ids.rs` + unit tests.
2. Schema v12 + `store/aliases.rs` + `resolve_ticket_id` wired into the cores, then the alias matrix.
3. Random allocation, `num` demotion and `created_at` ordering, then perf.
4. Shape parsers (mirror, sync, duplicates, board, order) and `was:` render/import/adopt.
5. Convert the test suite to captured or seeded ids.
6. `migrate/`, the CLI, then `tests/migrate_ids.rs`.
7. SPA + `just spa`.
8. SPEC, CHANGELOG, goldens, `MD_FMT_VERSION`, SKILL.md; then `just check`, the embeddings leg, Playwright and `e2e-loop.sh`.
9. After release (manual, by the owner): stop `ticket serve`, then run `ticket migrate ids --dry-run`, then `ticket migrate ids`.

## Risks

- **Test churn.** About 57 test files hard-code `TCK-000N`/`TST-000N`. This is the bulk of the work, so it needs a shared `new_ticket() -> id` helper before converting.
- **Unmigrated branches.** Legacy dirs that arrive later fail adoption as a conflict, with the `migrate ids` hint. Two branches that independently allocated `TCK-j36d` map to the same hash and surface as a TCK-m1gx duplicate. That is detected, not silent.
- **Running server.** A `ticket serve` running during the migration sees every id vanish. The command cannot detect one, so help and the dry run say to stop it first.
- **Mention rewrite misses** ranges and bare numbers (`0002/0003`). Those stay decodable through the alias table.
- **Per-clone `num`.** The rank seed still uses the local `num` until TCK-an1q.

## Resolved questions (2026-11-13)

Decided by the owner; where the text above says otherwise, these win.

- **Dirty-tree rule:** refuse on tracked changes and on anything (tracked or untracked) under the task dir; untracked files elsewhere are ignored.
- **Cross-project mentions:** rewritten too (applied to steps 1, 3 and 5 above). All registered projects migrate in one run, so the full old→new mapping is known; a mention of an unregistered or unknown shortcode is left alone.
- **`was` in markdown:** shown in the `task <ID>` view (contract change: goldens + `MD_FMT_VERSION`).
