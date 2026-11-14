# Question editing: reword a question in place (DRAFT)

> **Status: light draft.** The questions feature is being redesigned in another session (see TCK-h33c, the questions.md git-conflict work). Everything below is provisional, and the open design points are recorded as questions on this ticket rather than decided here. Re-check this spec against the redesign before implementing.

## Problem

Questions have no edit verb (`add` / `answer` / `approve` / `resolve` / `reopen`). A badly worded question can only be fixed by `resolve` plus a fresh `add`. That leaves a dead qid in the log and splits the discussion across two ids. Comments already have `edit`.

## Root cause / where it lives today

- Since TCK-0131 a question is the fold of events in the ticket's `discussion.jsonl` (`crates/ticket/src/discussion.rs`). The ops enum (`discussion.rs:65`, names at `:106-115`) has `comment.edit` but no question counterpart. The fold (`:725-760`) has no branch that rewrites a question's text or suggestions.
- The question cores (`crates/ticket/src/questions.rs:107-330`: `add_with` … `reopen_with`) expose no edit, and neither does the CLI tree nor `/api/*`.
- The line parser rejects unknown ops (`discussion.rs:542-546`, "written by a newer ticket? — upgrade ticket"). **A new `question.edit` event makes an older binary treat that ticket's `discussion.jsonl` as unparseable** (a conflict) until it upgrades. This is the same rollout concern every new event op has.

## Proposed change (provisional)

- **Event:** `question.edit` with `text` and, if allowed, `suggestions`. It is appended like every other op (hybrid clock, `by` actor), and the fold applies it last-writer-wins by event order. Wording history is kept in the log (what was asked before stays recoverable). Whether the views show it is a question below.
- **Core:** `questions::edit_with(id, qid, patch)` behind the mirror lock, with the same import → write → regenerate path as the other verbs. FTS: unlike reopen, this changes searchable text, so the question text must be reindexed through the store helpers.
- **CLI:** `ticket task <ID> question edit <qid>` with a JSON patch on stdin (`{"question":"…","suggestions":[{"text":"…"}]}`, the same shape as one `question add` line). Prints the updated question block.
- **API:** `PATCH /api/tasks/{id}/questions/{qid}`, the same payload, published on the event hub so open Q&A panels refresh.
- **SPA:** an edit affordance in the question panel, modelled on comment edit. Rebuild `spa/dist`.
- **Guard:** see the questions. The draft default is "editable while `open` only", because once a suggestion is approved or an answer exists, the wording is the referent of that decision.

## Contract impact (provisional)

- SPEC §4.3 (new verb, guard, and whether an `edited` stamp appears in the JSON view); §5.2 / §5.2.1 (new event op, plus the older-binary note); §6 CLI tree (frozen: `cli_tree` and goldens move in the same diff); §7 (route). `MD_FMT_VERSION` moves if the question block gains an "edited" marker. Schema: probably none (the fold cache columns already hold text and suggestions; confirm against the redesign). SKILL.md gets the new verb. CHANGELOG line.

## Test plan (sketch)

- discussion.rs unit tests: codec round-trip for `question.edit`, fold order (edit after answer is refused or allowed per the guard), and concurrent edits from two clones fold deterministically.
- questions_commands.rs: edit rewords, `question list` and `task show` reflect it, and an edit outside the guard exits 1 with nothing written.
- search: `--scope questions` finds the new wording, not the old.
- `discussion_sync.rs` / `shared_state_sync.rs`: an edit made in one clone imports in the other.
- parity.rs (CLI vs PATCH), sse.rs (one frame per edit), Playwright edit flow, cli_tree and goldens re-pinned.

## Done criteria

- Every question below is resolved and the spec is updated to match the questions redesign.
- `question edit` works through the CLI, the API and the SPA, the guard holds, git round-trips the edit, and FTS is current.
- `just check`, `cargo test --features embeddings`, Playwright and `scripts/e2e-loop.sh` are green. SPEC and CHANGELOG change in the same commit.
