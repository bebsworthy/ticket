Slice of TCK-1re7. Written 2026-11-24 from a read of the code at 458251f. Paths are under `crates/ticket/src/` unless they start with `spa/`. Line numbers move.

## `brief`
- `## Report` after `## Spec`, when non-empty.
- `## Reports from linked tickets` after `## Parent`, omitted when empty: live blockers (closed ones included), then children. Each is `### <ID> · <title> · <status>`, then its `## Result` and `## Decisions` sections, or the whole report when it has neither. Sections are found by level-2 ATX headings outside fences, ASCII case-insensitive (reuse the fence rules of `questions/markdown.rs`).
- Caps: 4,000 characters per ticket (`BRIEF_PARENT_CAP`), 12,000 in all; a ticket past the total is one line: `- <ID>: ticket task <ID> report get`. A ticket that is both blocker and child appears once.
- Footer: `record:` line keeps `spec append` for the plan; a new line before `finish:`: `- report: ticket task <ID> report set` (`report template` shows the form): result, decisions, left out, checked.
- Goldens `brief-*` move; new `brief-reports.md`.

## Nudge
On a status change into `done` with an empty report (`move` and `update`; the old status differs), one stderr hint through `with_hint`: `<ID> is done without a report: ticket task <ID> report template`. Never in the JSON, never the exit code, not for `canceled`, not from the web UI.

## Skill (`skill/SKILL.md`)
- Data model: the report is what happened; the spec is the plan.
- Etiquette 6: write the report before `move done`.
- "When to set blocking": a default taken is recorded in the report, not the spec.
- New section after **Asking the human**:

```text
## Reporting the work

The report (`ticket task <ID> report`) says what happened: the result, the
decisions you took, what you left out, what you checked.
`report template` prints the form.

- **Decide or ask.** Ask before building when the choice is costly to undo,
  changes a contract, deletes data, spends money, or contradicts the spec or
  an earlier answer. Otherwise decide, build and report it. Never ask
  whether what you already built is OK.
- **Decisions:** the most debatable first. Say what you chose over what, why,
  what undoing it costs, and the source: `my call`, a question id, or
  `told in chat`. Never write that the human approved something they did
  not.
- **While you work:** `report append` decisions as you take them, and
  handover notes if you stop early. Before `move done`, tidy it into a
  report with `report set`.
- **Checked:** what you ran, and what you did not cover.
- A small ticket needs one line. Facts that outlive the ticket belong in the
  project's docs; link to them.
- Reviewers comment on the report. Fix it or ask a question, then close the
  comment.
```

The managed AGENTS.md/CLAUDE.md block does not change (TCK-tdvj keeps it minimal).
