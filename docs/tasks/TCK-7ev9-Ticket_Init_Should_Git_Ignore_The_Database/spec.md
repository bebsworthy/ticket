# `ticket init` git-ignores the database

## Problem

A fresh `ticket init` creates `.ticket/{config.toml,ticket.db,ticket.db-wal,ticket.db-shm,ticket.db-mirror.lock}` and leaves `?? .ticket/` in `git status`. The database is per-checkout state (ARCHITECTURE §4 marks it "ignore") and must never be committed: a stray `git add -A` commits a binary `ticket.db` (ADR 0003 §3 / finding F5). This repo only survives because of a hand-written `/.ticket/*.db*` rule in the root `.gitignore`.

## Root cause

`init_with` (`crates/ticket/src/project/commands.rs:117`) creates the database (`Store::open`, :152), task dir and config, then calls `ensure_merge_setup` (:367), which maintains only the `.gitattributes` block (`project/gitattributes.rs:89`) and the per-clone merge driver (`project/git_driver.rs`). Nothing writes an ignore rule. The "config present" arm (`init_on_existing_config`, :244) also ends in `ensure_merge_setup`, so a re-run fixes nothing either.

Other local-only files that land in `.ticket/` and are equally uncommittable: `ticket.db.pre-ids-<stamp>` and `tasks.pre-ids-<stamp>/` (`migrate/mod.rs:487-491`), `lost+found/` (`sync/resolve.rs:238`).

## Proposed change

1. New module `project/gitignore.rs` that maintains `<root>/.ticket/.gitignore` with the same managed-block technique and guarantees as `gitattributes.rs`: only the `# >>> ticket` … `# <<< ticket` lines are ours, appended when absent and rewritten whole when they differ, atomic temp + rename, an up-to-date block writes nothing, a begin line without its end line is an `Invalid` error. Factor `upsert_block` / `render_block` / `write_atomic` out of `gitattributes.rs` into a shared helper rather than copying them.
2. Block content (allowlist, ratified in q-dw930fn):
   ```
   # >>> ticket
   *
   !.gitignore
   !config.toml
   # <<< ticket
   ```
   An allowlist covers the database, WAL/SHM, the lock, the `pre-ids` backups, `lost+found/` and anything added later, while keeping `config.toml` (which must be committed) and the ignore file itself visible. The file lives inside `.ticket/`, so it is correct whether the project is at the repo root or in a subdirectory, and it needs no root `.gitignore` edit.
3. Call it from both init arms: rename `ensure_merge_setup` → `ensure_repo_setup`, returning the gitignore outcome alongside the other two. Written even outside a git repo, like `.gitattributes`.
4. Output: an additive line `gitignore: <path> (updated|present)` after the `gitattributes:` line. `--json` gets an additive `gitignore: {path, status}` field (`InitData`, :410; reuse `GitattributesData`'s shape).
5. Optional, cheap: if `git ls-files --error-unmatch .ticket/ticket.db` succeeds (the DB is already tracked, which an ignore rule cannot fix), print `hint: .ticket/ticket.db is tracked by git — run git rm --cached .ticket/ticket.db*` (exit 0). Use `mirror/git.rs` to spawn git, and skip outside a work tree.
6. Dogfood follow-through (in the implementation commit, not a tool change): run `ticket init TCK` here, commit `.ticket/.gitignore`, and drop the now-redundant `/.ticket/*.db*` / `!/.ticket/.gitkeep` lines from the root `.gitignore` (only if `git status` stays clean).

## Contract impact

- SPEC §8 rules 2 and 3: "ensure the `.gitattributes` block, the `.ticket/.gitignore` block and the merge driver". Add a `.ticket/.gitignore` paragraph next to the `.gitattributes` one, and add the new output line and JSON key. SPEC changelog entry plus a CHANGELOG line.
- ARCHITECTURE §4 on-disk table: add `.ticket/.gitignore (commit)`.
- Init output is not golden-pinned, and the precedent for an added init line (TCK-0130 `gitattributes:`, TCK-0135 `merge driver:`) is no `MD_FMT_VERSION` move. Follow it: no golden or `MD_FMT_VERSION` change. Confirm with `scripts/check-goldens.sh`.
- CLI tree: unchanged. Schema: unchanged.
- SKILL.md: no change needed.

## Test plan

- `tests/project.rs` (next to `init_writes_the_gitattributes_block_and_a_rerun_is_byte_stable`, ~:211):
  - fresh init writes exactly the block, `data.gitignore.status == "updated"`, markdown has the `gitignore:` line;
  - a re-run reports `present` and the file bytes are unchanged;
  - user lines outside the block survive a rewrite, and a stale block is replaced;
  - an unterminated begin line → exit 1, file untouched.
- Unit tests in the shared block helper (moved from `gitattributes.rs`, so both callers stay covered).
- Real git (hermetic temp repo, as in `tests/checkout.rs`): `git init`, `ticket init`, `ticket task new x`, then `git status --porcelain` lists `.ticket/.gitignore` and `.ticket/config.toml` but no `ticket.db*` or lock file; after a `migrate ids` and a `sync --keep-db`, still no `pre-ids`/`lost+found` entries.
- A tracked-DB hint test, if step 5 is implemented.

## Done criteria

- Fresh `ticket init` in a git repo → `git status` shows only committable files under `.ticket/`.
- Re-run is byte-stable and reports `present`; an existing project picks the block up on its next `ticket init` re-run.
- SPEC §8, ARCHITECTURE §4 and CHANGELOG updated in the same commit; `just check` green; `cargo test --features embeddings` green.
