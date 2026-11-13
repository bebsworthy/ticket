## Goal

The `history:` block in `ticket.md` frontmatter (TCK-0118, rendered in
`render_ticket_md_with_parent`) conflicts in git whenever two clones each record a move. Move
it into a per-ticket, append-only `<ID>-<slug>/history.log` that git merges with its built-in
`merge=union`. Import folds whatever the union produced.

## Design

**Format.** One `StatusEntry::token()` per line (`todo@2026-08-24T10:20:00Z`), each ending in
`\n`. No header or comments. Written oldest first, in folded order, by a new
`mirror::render_history_log`. Omitted while the history is empty (a legacy ticket), as
`history:` is today.

**Fold** (`model::fold_status_history(raw, status)`), shared by import, adoption and the
renderer, so the DB always holds the folded form:
1. Canonicalize newlines (`canonicalize_newlines`, `mirror/import.rs`) and strip a BOM.
2. Skip blank lines and conflict-marker lines (`<<<<<<<`, `|||||||`, `=======`, `>>>>>>>`). A
   plain merge without `.gitattributes` leaves markers around two appends; skipping them
   yields the union (a diff3 base section only repeats entries).
3. Each remaining trimmed line must pass `StatusEntry::parse_token` with a known status and a
   canonical timestamp (today's `parse_history` checks). Any invalid line makes the whole file
   a conflict, preserved as-is.
4. Stable sort by timestamp. This replaces `parse_history`'s non-decreasing *rejection*:
   union output is ours-then-theirs, so disorder is normal. Ties keep file order, except that
   in the final run of equal timestamps an entry naming the file's `status:` sorts last.
5. Drop exact duplicate tokens anywhere (the same move seen by both sides).
6. Collapse consecutive same-status entries, keeping the earliest (SPEC §4.1: same-status
   writes record nothing).
7. The last entry must name `ticket.md`'s `status:`, or the file is a conflict (the
   `history_mismatch` text plus a hint: set `status:` to …, or append `<status>@<now>`).
   Otherwise `status_changed_at` follows it, as today.

Union artifacts: duplicates (step 5), interleaving (4), CRLF (1), markers (2), and a missing
trailing newline: the last line parses without one, and a temp-repo probe showed git's union
output inserts it anyway. The render always writes it.

**Sync unit.** `history.log` is a fourth mirror file. Its own `mirror_state` row gives drift
classification, `.tmp` stray handling, the directory rename and purge for free.
- It imports through the **`ticket.md` arm**: when either file drifted, `decide_drifted_file`
  builds one `ParsedTicketMd` from the on-disk `ticket.md` plus the folded log, and
  `apply_ticket_md` runs unchanged (replace-whole-when-different; a history-only edit keeps
  `modified_at`). Importing them separately breaks: a `status:` edit imported first appends
  its own entry, which then collides with the pulled log. Clean DB → import; both sides moved
  → conflict, as today.
- A deleted log with a recorded hash is a conflict, like any file. `--keep-file`/`--keep-db`
  accept `<ID>:history.log`. An absent log with no recorded hash and an empty DB history is
  normal, so `MIRROR_FILES` users (audit, `repair_missing_files`) skip it per ticket.
- **Legacy `history:`** stays accepted in `RawFrontmatter`. When both the block and
  `history.log` exist (an old-binary branch merged into the new layout), the fold input is
  their concatenation. Regeneration drops the block.

**`.gitattributes`.** New `project::gitattributes::ensure(root, task_dir)`:
- Idempotent. It rewrites only a `# >>> ticket` … `# <<< ticket` block in
  `<root>/.gitattributes` (the delimited-block technique `skill/` uses for AGENTS.md), leaving
  user lines alone.
- Line: `<task_dir>/**/history.log merge=union`, from the configured `task_dir`.
- Called from `init_with` on both the fresh branch and `init_on_existing_config`'s rule-3
  no-op, so re-running `ticket init` installs it. Written even outside git (harmless).
- Init output gains `gitattributes: <path> (updated|present)`; `InitData` gains a field
  (additive JSON). TCK-0131, TCK-0132 and TCK-0135 add their lines to the same block through
  this helper; whichever lands first builds it exactly as specified here.

**Unchanged:** `hashes::revision` still covers the folded `status_history` (no stored
revision moves). `status_changed:` stays in `ticket.md`: it is the only stamp a legacy ticket
has and it moves only with `status:`.

## Files & functions to change

- `crates/ticket/src/model/mod.rs`: `fold_status_history`, beside `StatusEntry`.
- `crates/ticket/src/mirror/mod.rs`: `MIRROR_FILES` (four names, with per-ticket expected
  files); `render_ticket_md_with_parent` drops the block; new `render_history_log`;
  `regenerate_ticket_impl` writes or skips the log; `regenerate_file_forced` arm; module docs.
- `crates/ticket/src/mirror/import.rs`: a `history.log` arm in `decide_drifted_file` routed
  into the `ticket.md` import; `parse_history` delegates to the fold; `force_import_file` arm;
  `adopt_dir` reads the log; docs.
- `crates/ticket/src/sync/mod.rs` (audit and repair iteration); `sync/resolve.rs` (PATH
  forms).
- `crates/ticket/src/project/commands.rs`; new `project/gitattributes.rs`; `project/mod.rs`.
- `scripts/seed-history-from-git.py`: it skips only files with a `history:` block. Once no
  file has one, a re-run would seed every ticket and overwrite real logs. Make it skip a
  directory holding `history.log` and write the log, or retire it.
- `docs/SPEC.md` §4.1 `status_history`, §5.2 tree and layout, §5.2.1 (rewritten as
  "`history.log` on import"), §8 init, Changelog; `CHANGELOG.md`; `docs/ARCHITECTURE.md` §4.

## Migration of existing files

No schema change. TCK-0129's catch-up flag also fires on a clean `ticket.md` with a `history:`
key; the mutating `ticket sync` regenerates it (log written, block dropped). Per registered
repo: `ticket init <CODE>`, then `ticket sync`, then commit both. The dogfood repo has no
`.gitattributes` today. Clones that pull first are fine: git reads the committed attributes,
and fold step 2 covers a merge done without them.

## Contract changes

Mirror layout (new file, block removed); the init output line and JSON field. History is
mirror and JSON only, so no CLI render and no golden changes, and `MD_FMT_VERSION` stays (the
TCK-0118 precedent in `render/mod.rs`).

## Test plan

- Fold units (`model`): disorder, duplicates, repeats, the final-tie rule, missing final
  newline, CRLF, markers, an invalid token, a last-entry mismatch, and idempotence
  `fold(render(fold(x))) == fold(x)`.
- `tests/status_history.rs` re-targeted at the log: a pulled log replaces the history and the
  stamp follows; history-only keeps `modified_at`; status-only appends; a legacy block imports
  and is dropped; block plus log → union. Adoption from both files, plus a mismatch conflict.
- `tests/mirror.rs` byte-exact example re-pinned; a legacy ticket writes no log.
- Git probes (hermetic repo, attributes on): moves of different tickets merge clean; moves of
  the same ticket conflict only on `status:`, and once `status:` matches the latest entry
  `ticket sync` exits 0.
- `tests/project.rs` / `project_cli.rs`: init writes the block, a re-run is byte-stable, user
  lines survive, a custom `--task-dir` lands in the pattern.
- `tests/kill_points.rs`: `TICKET_TEST_POISON_MIRROR=history.log` heals on the next sync.
- `tests/seed_history.rs`; the e2e-loop golden tree (+ `history.log`); a fold target in
  `fuzz_parsers.rs`. Gates per the Definition of done, including e2e-loop.

## Step order

1. Fold plus `parse_history` delegation (no layout change). 2. Gitattributes helper plus
init. 3. Render and write the log, the import arm, adoption, legacy tolerance. 4. Catch-up
flag (TCK-0129 hook), seed script, SPEC/CHANGELOG/ARCHITECTURE; commit.

## Risks

- A move writes two files, not atomically together. A crash between them leaves the log clean
  but stale (the guard regenerates it); a commit taken inside that window carries the
  mismatch until the next sync.
- The fold's sort silently fixes misordered hand edits, which are rejected today.
- The three-file assumption is spread wide (`MIRROR_FILES` users, resolve PATH forms, the
  stale count); each needs the optional-when-empty rule.

## Resolved questions (2026-11-13)

- (Settled 2026-11-13.) The actor slot is TCK-0137's space-free token form `status@at@<actor>`
  (actor percent-encoded). This ticket's parser accepts and ignores the optional third `@`
  field, and the fold's dedupe key is `(status, at)`, so a line with and a line without an
  actor fold to one entry, preferring the one with an actor. history.log changes format once.
