# Stop the generated `questions.md` from conflicting in git

> Approach pending question on this ticket. This spec is drafted around the **recommended option B: stop committing `questions.md`, keep generating it locally**. Options A and C are summarised at the end so the spec can be switched if the answer differs.

## Problem

`questions.md` is a generated, never-imported view of the question fold (SPEC §4.3, §5.2 layout line 336), but it is committed. When two branches both touch a ticket's questions, git's text merge conflicts on the view and **stops the merge**, even though the real data (`discussion.jsonl`, `merge=union`) merges cleanly. ADR 0003 measured 1 conflict per contended merge with the `ticket.md` driver (the only one left was `questions.md`) and 2 without. Questions v2 (TCK-1hys / TCK-97av: context, option detail, mermaid, images) will make the file much larger and more conflict-prone. TCK-97av is blocked on this ticket.

## Root cause

- The view is written into the committed task dir with every other mirror file: `MIRROR_FILES` (`crates/ticket/src/mirror/mod.rs:145`), rendered by `render_questions_md` (`mirror/mod.rs:883`), and regenerated on every question op (`mirror/mod.rs:1585`, `:1723`).
- The managed `.gitattributes` block (`project/gitattributes.rs:64-82`) gives `history.log`, `discussion.jsonl` and `_purged.log` `merge=union` and `ticket.md` `merge=ticket`, but nothing for `questions.md`. So git uses the text merge, and two different renders of one ticket's questions always collide.
- ticket already copes **after** the merge: a pulled view with pending events is regenerated (`sync/mod.rs:293-305`, `mirror/mod.rs:1856-1884`, `refine_questions_view` `sync/mod.rs:1444`, SPEC §5.2.1 line 459). The failure is entirely git-side, before ticket runs.

## Proposed change (option B)

1. **Ignore the view.** Add a managed `# >>> ticket` block to `<task_dir>/.gitignore` containing `questions.md` (matches at any depth). Use the shared block helper TCK-7ev9 factors out of `gitattributes.rs`, so this lands after or with TCK-7ev9. It is written by `ticket init` (fresh and re-run), like the `.gitattributes` block, with an init output line `task-dir gitignore: <path> (updated|present)` and the JSON field `task_dir_gitignore`.
2. **Keep generating it locally** for local readers (an editor, `grep`, an agent without the binary). It stays a `MIRROR_FILES` member with its own `mirror_state` row.
3. **Absent is normal.** A fresh clone or worktree has no `questions.md`. When the audit finds it absent with a row present, it treats that as regenerable, not `missing`. The next mutating pass (or adoption) writes it quietly, with no report line. Adjust `run_audit` / `file_verdicts` for this one basename.
4. **Simplify the view-sync special cases, which can no longer occur.** Because nobody else's render arrives through git, delete the TCK-0131 "pulled view" handling: `sync/mod.rs:293-305`, `refine_questions_view` (`:1444`), the `content_clean` path in `mirror/mod.rs:1856-1866`, and the `lost+found` archive of a superseded view. Keep the Q-034 hand-edit conflict as it is (a local hand edit of an ignored view is still never imported). Alternatively make it overwrite-with-note; not proposed, since it is a separate behaviour change.
5. **Existing repositories (one-time).** An ignore rule does not untrack files. `ticket init` (re-run) prints `` hint: N questions.md files are still tracked — run `git rm --cached -r --quiet -- '<task_dir>/**/questions.md'` and commit `` when `git ls-files` finds any (through `mirror/git.rs`, inside a work tree only). ticket itself never touches the index (TCK-0136 policy). CHANGELOG upgrade note: merging a branch that still tracks and edits a `questions.md` after the untrack commit gives a one-time modify/delete conflict; resolve it with `git rm`.
6. **This repo:** run the untrack in the implementing commit.
7. **SKILL.md:** `questions.md` is a local, uncommitted view; read questions with `question list`. Nothing else changes for agents.

## Contract impact

- SPEC §5.2 layout comment (`questions.md  # generated Q&A view, local only, git-ignored`). SPEC §5.2.1: remove the "`questions.md` beside it" bullet (line 459), and absent is regenerable. SPEC §4.3 ("stays a generated, never-imported view"): add "not committed". SPEC §8: the task-dir `.gitignore` block and its init line/JSON field. SPEC changelog plus CHANGELOG.
- ARCHITECTURE §3 ("`questions.md` is generated and never imported") and §4 on-disk table: mark it local.
- Markdown output: the `sync` report loses the "pulled view" conflict record. If any golden pins it, re-pin it and bump `MD_FMT_VERSION`; `scripts/check-goldens.sh` decides. The init line is additive, following the TCK-0130 precedent (no golden).
- CLI tree: unchanged. Schema: none.

## Test plan

- `tests/project.rs`: init writes `<task_dir>/.gitignore` with the block; a re-run is byte-stable; user lines are kept.
- `tests/discussion_sync.rs` / `tests/shared_state_sync.rs` (real git, two clones): both sides add or answer questions on the same ticket, then `git merge` completes with **no conflict**; `ticket sync` replays the events and `questions.md` on disk equals the render of the merged log. This is the ticket's required two-clone test.
- A fresh clone has no `questions.md`; `ticket sync` (and the first mutation) writes it without reporting `missing`; `git status` stays clean.
- A hand edit of `questions.md` with nothing pending is still a Q-034 conflict (`tests/mirror.rs`).
- The tracked-files hint fires on a repo that still tracks the view and is silent after `git rm --cached`.
- Delete or adjust the tests for the removed pulled-view paths (`sync.rs`, `sync_cli.rs`, `resolve.rs`, `discussion_sync.rs`); grep them for `pulled view`.
- `scripts/e2e-loop.sh` green.

## Done criteria

- A contended merge in the ADR 0003 scenario yields 0 git conflicts from `questions.md` (with or without the `ticket.md` driver).
- A fresh clone regenerates the view locally, silently; the dogfood repo no longer tracks any `questions.md`.
- `just check`, `cargo test --features embeddings`, `scripts/e2e-loop.sh` green; SPEC, ARCHITECTURE, SKILL.md and CHANGELOG change in the same commit.

## Alternatives (if the question picks another option)

- **A: keep committing, merge rule plus regenerate.** Add `<task_dir>/**/questions.md merge=ticket` to the `.gitattributes` block, and make `ticket merge-file` keep *ours* (exit 0) when `--path` ends in `questions.md`. The existing pulled-view regeneration then fixes the bytes on the next sync. It works only in clones where the per-clone driver is registered; elsewhere it falls back to text conflicts as today. Commit diffs keep the view churn.
- **C: stop generating it at all.** Same as B, but also remove `questions.md` from `MIRROR_FILES`, the renderer and every code path that deals with it. `question list`, the SPA and `discussion.jsonl` are the only surfaces.
