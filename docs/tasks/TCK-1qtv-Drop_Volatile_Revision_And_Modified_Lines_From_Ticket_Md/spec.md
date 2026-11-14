## Goal

Stop `ticket.md` from changing on writes that carry nothing shareable. Every write rewrites
`modified:` and, when a hashed field moved, `revision:` (`render_ticket_md_with_parent`,
`crates/ticket/src/mirror/mod.rs`). That includes comment and question ops
(`bump_modified_at`, `store/comments.rs`) and rank-only drags (`apply_board_order` /
`update_ticket_tx`, `store/tickets.rs`), so two clones touching one ticket always conflict.
Remove both lines from the file; keep `revision` and `modified_at` in the DB, where every
consumer already reads them.

## Design

- **`revision:` goes.** No code reads it from the file: `ParsedTicketMd.revision` is "parsed
  for strictness, never trusted as data" (`mirror/import.rs`), and the import decision
  compares `mirror_state.ticket_revision` with the DB revision (`db_side_is_clean`), not the
  line. `hashes::revision` and its byte stream are unchanged, so no stored or golden value
  moves.
- **`modified:` goes.** `modified_at` stays a DB column with every bump rule and becomes
  per-checkout activity, like comments. Import already ignores `parsed.modified`
  (`apply_ticket_md` stamps now through the store); only adoption reads it.
- **Adoption without `modified:`** (`adopt_dir` currently requires it). New rule:
  `modified_at = max(created, closed, status_changed, last history entry, legacy modified:
  when present)`. String max is correct because every value is canonical. `status_changed`'s
  fallback becomes `closed`, else `modified`, else `created`. Why this source:
  - Deterministic: two clones adopting one commit agree.
  - Never "just now": a file mtime after `git clone`/`checkout` is checkout time, which would
    mark every ticket in a fresh clone as touched today. TCK-1s8b kept `modified_at` on
    history-only imports for exactly this reason. That rules out the description's "file
    times".
  - No subprocess: `git log` per directory is slow at 10k tickets and absent outside git, and
    `project/worktree.rs` reads git state from files on purpose.
  - Cost: description-only or spec-only edits are invisible to a fresh clone. It
    under-reports and never fabricates; the legacy `modified:` term keeps today's exact
    values while old files remain.
- **Legacy tolerance.** `RawFrontmatter` keeps `modified` and `revision` as accepted keys
  documented like `priority` (tolerated, dropped, never a conflict). `deny_unknown_fields`
  stays.
- **Blank-line separated frontmatter (decided 2026-11-13).** git merges touching hunks as one
  conflict, so one side editing `title:` and the other `status:` on the next line conflicts even
  with the volatile lines gone. Fields that change independently are separated by one blank
  line, so plain git merges edits to different fields without the TCK-9rzk driver. Fields that
  always change together stay as one group without blank lines: `status` / `closed` /
  `status_changed`. Groups, in order:
  `id, was` (TCK-17w7's `was:` never changes after the migration) · `title` ·
  `status, closed, status_changed, history` (`history` until TCK-sdzx moves it out) · `theme` · `release` · `created` ·
  `blocks` · `related` · `parent` · (TCK-an1q `rank`) · (TCK-mjzs `assignee`) · (`deleted`).
  YAML and `serde_yaml` accept blank lines in a mapping. The parser accepts both the old
  dense layout and the new one (canonical = new), and "outdated" detection (see Migration)
  treats a dense file as needing one regeneration. Same-field edits on both sides, including
  concurrent additions to a flow list such as `blocks: [..]`, still conflict; that is
  TCK-9rzk's job.
- **Field order** is the group order above: `id, was, title, status, closed, status_changed,
  history, theme, release, created, blocks, related, parent[, rank][, assignee][, deleted]`.
  TCK-sdzx removes `history`; TCK-an1q adds `rank`; TCK-mjzs adds `assignee`.
- **Catch-up regeneration** (the shared hook TCK-sdzx and TCK-an1q extend). A clean file is
  never rewritten today; the stale count only counts it (`audit_one_ticket`, `sync/mod.rs`).
  New `mirror::import::legacy_frontmatter_keys(bytes)` line-scans the frontmatter for retired
  keys (`priority`, `modified`, `revision`) on the bytes `audit_one_ticket` already reads.
  The mutating `ticket sync` regenerates each flagged clean ticket via `regenerate_ticket`
  (guard on: clean bytes cannot lose a hand edit). The read-only audit reports an additive
  `outdated: N` (markdown line plus `--json` key). One sync per project gives one reviewable
  format commit.

## Files & functions to change

- `crates/ticket/src/mirror/mod.rs`: drop the two pushes in `render_ticket_md_with_parent`;
  update the "Format contract" field list in the module doc.
- `crates/ticket/src/mirror/import.rs`: legacy keys in `RawFrontmatter`; keep
  `ParsedTicketMd.modified` (adoption reads it) and drop or `#[allow(dead_code)]` `revision`;
  the `adopt_dir` derivation; new `legacy_frontmatter_keys`; Parsers/Adoption docs.
- `crates/ticket/src/sync/mod.rs`: an `outdated` flag in `audit_one_ticket` / `TicketAudit`;
  a regeneration step after `run_imports_and_adoptions` (sets `imports_changed`); the
  `build_report` line and key.
- `crates/ticket/src/task/order.rs`: the `order_set_with` doc ("mirrors whose `modified:`
  line moved").
- `docs/SPEC.md` §4.1 `modified_at`, the §5.2 example, the §5.2.1 `status_changed:` adoption
  fallback, Changelog; `CHANGELOG.md`.
- `scripts/seed-history-from-git.py`: keep reading `modified:` from old commits, add
  `created:` as the last fallback, fix the docstring's "its `revision:` line only".

## Migration of existing files

No schema change. TCK-sdzx and TCK-an1q extend the same catch-up flag, so land the three
together and run the per-repo sync once: every file is rewritten once, in one format commit. For every registered project (all on
this machine): after TCK-17w7's migration, run `ticket sync` (rewrites outdated clean files)
and commit. Drifted or conflicted files keep their bytes and lose the lines on their next
import or resolution. Other clones get the files through git as ordinary content. Old files
with the lines import and adopt indefinitely.

## Contract changes

The mirror layout (SPEC §5.2) loses two lines. CLI markdown is unchanged (`task <ID>` still
prints `modified …` and `revision: …` from the DB), so no golden moves, `MD_FMT_VERSION` stays
and `check-goldens.sh` needs nothing. Precedent: TCK-3caf/0118 changed the mirror and kept
`MD_FMT_VERSION`, which versions `render/` (its doc block in `render/mod.rs`). Additive:
`outdated` in `ticket sync` output and `--json`.

## Test plan

- `tests/mirror.rs`: re-pin the byte-exact SPEC example; a comment add and a question add
  leave `ticket.md` bytes identical.
- Legacy fixtures in `tests/import.rs`, `import_cli.rs`, `status_changed.rs`,
  `status_history.rs`, `seed_history.rs` still import; add new-shape fixtures. The `revision:`
  contains-assertions (`import.rs:605`, `:946`) become absent-assertions.
- Adoption: no `modified:` → the max rule (closed, history and status_changed cases); a
  legacy `modified:` later than the rest is kept; a malformed one conflicts as today.
- Sync: a legacy clean file audits `outdated: 1`; the mutating sync rewrites it, exit 0; a
  drifted legacy file imports rather than force-regenerating.
- `fuzz_parsers.rs`: keep the legacy seed keys, add a corpus entry without them.
- Git probe (hermetic temp repo): A edits the title while B adds a comment (B's `ticket.md`
  unchanged) → clean; A edits the description while B edits the spec → clean.
- Gates: `just check`, `cargo test --features embeddings`, `scripts/e2e-loop.sh` (mirror
  behavior; its golden tree checks file names and a few `status:`/`title:` lines).

## Step order

1. Parser tolerance plus the adoption derivation, with tests against old files.
2. The renderer drop plus re-pinned mirror tests.
3. The `outdated` audit and catch-up regeneration.
4. SPEC, CHANGELOG, script docstring; commit `feat(TCK-1qtv): …`.

## Risks

- **Adjacent lines still conflict.** In a temp-repo probe, one side changing `title:` and
  the other `status:` on the next line conflicted, because git merges touching hunks as one
  conflict. Removing volatile lines is necessary, not sufficient; the blank-line layout above fixes it for
  edits to different fields.
- A script grepping `revision:` out of `ticket.md` breaks. None in-repo: the skill and SPA
  don't read it; `task <ID>` and `--json` remain the sources.
- A fresh clone's `modified_at` is older than the true last activity (documented).

## Resolved questions (2026-11-13)

- None. (Blank-line layout settled: see Design.)
