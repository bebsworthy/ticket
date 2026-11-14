## Goal

Make concurrent edits to one `ticket.md` on two branches merge per field instead of per line. With the final layout (TCK-1qtv drops `revision:`/`modified:`, TCK-sdzx moves `history:` out, TCK-an1q adds `rank:`), plain git still conflicts whenever two clones touch adjacent frontmatter lines, for example a title edit on one side and a status move on the other. The driver is an **optional convenience**: `.gitattributes` is committed, but `merge.<name>.driver` lives in `.git/config`, which is never committed. A clone without the driver falls back to git's built-in text merge and stays correct. This ticket covers `ticket.md` only. `history.log`, `discussion.jsonl` and the rest use `merge=union` (TCK-sdzx/0131), and `spec.md` uses the default text merge.

## Design

**Installation (`ticket init`, fresh and re-run).** Both arms of the init decision table (`init_with` fresh path and `init_on_existing_config`, the "fresh clone / fresh machine" path) end with `ensure_merge_setup(root, task_dir_rel)`:
1. `.gitattributes` **at the project root**, so its patterns are relative to the project (correct even when the project is a subdirectory of the repo). It gets the line `<task_dir_rel>/**/ticket.md merge=ticket` inside the `# >>> ticket` … `# <<< ticket` block maintained by TCK-sdzx's `project::gitattributes::ensure` (TCK-sdzx blocks this ticket): the block is rewritten idempotently and atomically, and user lines outside it are never touched.
2. Driver registration runs only when `git -C <root> rev-parse --is-inside-work-tree` succeeds. Otherwise it is skipped, with a note line and no error. Init is rare, so this uses a `git config` subprocess, spawned through TCK-f1th's `mirror::git::run`, rather than a hand-written config writer, for the same reasons `rename_dir` shells out to `git mv`: quoting, includes, and linked worktrees, where `--local` writes the common config. It sets `merge.ticket.name = ticket field-level merge (TCK-9rzk)` and
   `merge.ticket.driver = exe='<abs current_exe>'; if [ -x "$exe" ]; then "$exe" merge-file %O %A %B --marker-size %L --path %P; else git merge-file --marker-size=%L %A %O %B; fi`.
   **Decision: an absolute path, guarded, instead of a bare `ticket`.** `~/.cargo/bin` is not on the PATH of non-interactive shells (CONVENTIONS), so git hooks and GUI clients would hit `ticket: not found`. That is exit 127, which git reads as a conflict with `%A` left as "ours", so the merge happens silently without the other side's text. The guard degrades to git's own text merge instead. Re-running `init` after the binary moves rewrites the value. The value is overwritten whenever it differs: the `merge.ticket` namespace belongs to us, and there are no knobs.
3. Init output gains additive lines: `gitattributes: added <line>|present` and `merge driver: registered|updated|present|skipped (not a git repository)`. `--json` gains `gitattributes` and `merge_driver` fields. Init markdown is not golden-pinned (`project/commands.rs` header: "provisional simple formatting").

**The driver: `ticket merge-file <O> <A> <B> [--marker-size N] [--path P]`.** This is a hidden clap subcommand (`#[command(hide = true)]`, the same mechanism `similar`/`index` use in default builds), so root `--help` stays byte-identical and no help or skill drift test moves. `main()` handles it **before** `run()`: it resolves no project, opens no store, emits no envelope, and writes nothing to stdout. Its exit code is exactly 0 (clean) or 1 (conflicts left in `%A`), **never ≥128**, because git treats an exit of 128 or above as a driver crash and fails the whole merge. Every internal error becomes the fallback path.

Algorithm (`mirror/merge.rs`, new; pure over bytes except for the `git merge-file` calls):
1. Read the three files. Parse each with `parse_ticket_md_any(bytes)`, which is `parse_ticket_md` without the `dir_id` check. Refactor `parse_ticket_md` to call it and then compare the id, because git hands the driver temp files and not the ticket directory.
2. **Fall back** to `git merge-file --marker-size=N -L ours -L base -L theirs A O B` (in place, exit 0 or 1) when any of these holds: a side fails to parse; the ids differ across the three sides; `O` is empty (add/add); or any side carries an unknown key. `RawFrontmatter` is `deny_unknown_fields`, so a file written by a **newer format** fails the parse with no extra version machinery. On a fallback, stderr says `ticket merge-file: <path>: falling back to a line merge (<reason>)`.
3. Merge each field three ways. Scalars (title, theme, release, created, parent, deleted, `was:` from TCK-17w7, `assignee:` from TCK-mjzs if landed): equal on both sides → take it; one side equals base → take the other; otherwise → **conflict**. `rank` never conflicts: when both sides changed it differently, the lower key wins (TCK-an1q; without the driver, TCK-an1q's import pre-pass applies the same rule to a rank-only marker hunk). `status` is merged as one tuple together with `closed` and `status_changed` (when the line still exists) so a merge never yields `status: done` with `closed:` empty. `blocks`/`related` use a **3-way set merge**: keep x if x is on both sides, or on one side and absent from base. Either side's addition lands and either side's removal applies; a pure union would resurrect deletions. The result is sorted byte-wise, matching `ORDER BY` in `store/links.rs`. Exhaustive destructuring (`let ParsedTicketMd { id, title, … } = …;`, no `..`) makes a future frontmatter field a compile error here until it gets a merge rule.
4. The description: write O/A/B descriptions to `tempfile::NamedTempFile`s, then run `git merge-file -p --marker-size=N -L ours -L base -L theirs`. A positive exit means body conflicts (markers kept in the text), and a negative exit means fallback. The result goes through `hashes::canonicalize_document`.
5. Emit **canonical bytes** through the one renderer. Refactor `render_ticket_md_with_parent(ticket, blocks, related, parent)` into `render_ticket_md_fields(&TicketMdFields)`, where `TicketMdFields` is the file view (frontmatter values plus description) built from either `(&Ticket, &TicketLinks)` or a merged `ParsedTicketMd`. The old functions become thin wrappers, so generated bytes do not change. For a conflicted scalar, the field's line is replaced by `<<<<<<< ours` / `field: A` / `=======` / `field: B` / `>>>>>>> theirs` (marker width N). The file then intentionally fails to parse, and `ticket sync` reports it as a conflict until a human resolves it, the same experience as any git conflict. stderr lists one line per conflicted field.
6. Write the result over `%A` and exit 1 if any field or body conflicted, else 0.

After a clean merge the file differs from the `mirror_state` hash and the DB has not moved, so the next mutation or `ticket sync` auto-imports it (TCK-7mwg's stale guard decides the post-pull cases).

## Files & functions (verified)

- `crates/ticket/src/cli/mod.rs`: add the `Commands::MergeFile { base, ours, theirs, marker_size: Option<usize>, path: Option<String> }` variant, `hide = true`, placed last.
- `crates/ticket/src/main.rs`: in `main()`, match `Commands::MergeFile` before `run()` and return `ExitCode::from(0|1)` directly.
- `crates/ticket/src/mirror/import.rs`: split `parse_ticket_md` into `parse_ticket_md_any` plus the id check. `description_of` stays the single body splitter.
- `crates/ticket/src/mirror/mod.rs`: `render_ticket_md_with_parent` becomes a wrapper over the new `render_ticket_md_fields`.
- `crates/ticket/src/mirror/merge.rs` (new): `merge_file(base, ours, theirs, marker, path) -> MergeOutcome`, `fallback_line_merge`, and `merge_scalar`/`merge_set`.
- `crates/ticket/src/project/commands.rs`: call `ensure_merge_setup` from `init_with` (fresh arm, after `registry.save()`) and `init_on_existing_config`; add the `InitData` fields.
- `crates/ticket/src/project/gitattributes.rs` (TCK-sdzx's helper: add the line) and `project/git_driver.rs` (new: `register_merge_driver(root) -> DriverOutcome`).

## Contract changes

- SPEC §8: rules 2 and 3 also ensure the `.gitattributes` line and, in a git work tree, the driver. Re-running remains the supported install path for a fresh clone. The §5.2 subsection "Merge driver (TCK-9rzk)" states the per-field rules, the fallback, and the conflict-marker shape. The §6 tree gets a hidden line `ticket merge-file <O> <A> <B> [--marker-size N] [--path P]   # hidden; invoked by git`. A CHANGELOG line ships in the same commit.
- The CLI tree gains a hidden command, and the root help bytes do not change. Add a parse test in `tests/cli_tree.rs`.
- No change to `MD_FMT_VERSION`, goldens or `STORAGE_SCHEMA_VERSION`: the driver emits the existing canonical format, and the renderer refactor is byte-identical (the goldens prove it).

## Test plan

- **Unit (`mirror/merge.rs`):** a scalar matrix (one-sided, both-same, both-different); the status/closed tuple; the set merge (add on one side plus remove on the other; concurrent removals; no resurrection); body conflict with frontmatter clean; field conflict with body clean; every fallback trigger (unparseable, unknown key, id mismatch, empty base); exit codes only ever 0 or 1.
- **Property:** for each file `render_ticket_md_links` generates in existing mirror tests, `merge(x, x, x) == x`, and parse → `TicketMdFields` → render reproduces the bytes. Hook this into `tests/fuzz_parsers.rs`'s deterministic harness so `merge_file` never panics on fuzzed triples.
- **Real git integration (`tests/merge_driver.rs`, new; hermetic):** use a tempdir with `HOME`, `TICKET_REGISTRY` and `TICKET_EMBED_MODELS_DIR` exported first, `GIT_CONFIG_NOSYSTEM=1`, a local `user.name`/`user.email`, and `current_dir` set to the tempdir. Run `git init`, `ticket init TST`, create a ticket, commit. Branch A renames the title and branch B moves the status, both edits adjacent in the frontmatter. (1) A control repo with the driver unset: `git merge` conflicts. (2) With the driver: the merge is clean, the file parses, and `ticket sync` exits 0 and imports both fields. (3) Both branches change the title: `git merge` exits non-zero, `git ls-files -u` lists the file, the markers wrap only the `title:` line, and the description is untouched. (4) Both branches edit the same description line: the frontmatter merges and the body has markers. (5) One side adds an unknown key: the fallback produces a line merge and exit ≤1 (git reports a conflict, not "driver failed"). (6) A binary path that does not exist in the registered value (rewrite the config): the guard produces `git merge-file`.
- **Init (`tests/project.rs` / `project_cli.rs`):** a fresh init writes both pieces; a re-run is byte-idempotent (no duplicate line; `merge driver: present`); a fresh clone (config present, no registry entry) installs both; a non-git directory gives `skipped` with exit 0; a pre-existing `.gitattributes` with foreign lines keeps them verbatim.

## Step order

1. Renderer refactor (`TicketMdFields`) and `parse_ticket_md_any`; existing goldens and mirror tests stay green.
2. `mirror/merge.rs` with unit and property tests.
3. Hidden `merge-file` subcommand and the `main()` early branch.
4. Init: the `.gitattributes` helper (reuse TCK-sdzx's) and driver registration; init tests.
5. Real-git integration test; SPEC §5.2/§6/§8, ARCHITECTURE §2 (`mirror/merge.rs`), CHANGELOG.
6. Manual, by the human: re-run `ticket init TCK` at the dogfood root to install the driver and commit `.gitattributes`.

## Risks

- Conflict markers inside the frontmatter make the file unparseable until resolved. That is intended and surfaces through `ticket sync`, but a user who commits the markers gets a conflict from every mutation (the existing unparseable-file path).
- Running `ticket init` inside a linked worktree hits `shortcode_bound_elsewhere` before reaching the driver step. Harmless, because the common `.git/config` registered from the main checkout already covers every worktree. Document it.
- An older `ticket` binary on another machine falls back on newer files because of `deny_unknown_fields`. That is safe by construction, but the line merge is less helpful.
- `git merge-file` returns a negative status on internal error, which becomes 255 at the shell level. Only the guard's `else` branch can surface that (the binary itself maps it to fallback). Accepted.

## Resolved questions (2026-11-13)

Decided by the owner; where the text above says otherwise, these win.

- **Both sides re-rank one card:** pick the lower `rank:` key, no conflict (consistent with TCK-an1q).

## Scope note (2026-11-13)

With TCK-1qtv's blank-line layout, plain git already merges edits to different fields. The driver therefore matters for same-field cases: concurrent `blocks`/`related` additions (3-way set merge), both sides changing the status group, and bodies `git merge-file` can't settle. Its output is the canonical renderer's, so it emits the blank-line layout too. Its tests should include a case that plain git already merges, to prove the driver never makes a clean merge worse.
