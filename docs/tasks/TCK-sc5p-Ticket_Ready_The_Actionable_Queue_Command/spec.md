## What

`ticket ready [--status S] [--explain]`, and one readiness rule in `store/readiness.rs` that `next`, `next --stream`, `plan` and `ready` all use (the board view, TCK-p3gf, reuses its SQL as a `TicketFilter` clause).

## The rule

A ticket is **ready** when it is open and live and none of these holds:

1. **Blocked**: a live ticket in an open status `blocks` it. All blockers must be closed (AND). Direct edges only: a blocker's own blockers do not count.
2. **Blocked through an ancestor**: rule 1 holds for an open, live ancestor (`parent`, any depth). A blocker inside that ancestor's own family (one of its descendants) is not inherited: "P is blocked by its children" must not stop the children.
3. **Waiting on a decision**: it has an open `blocking` question of its own (q-m2as7pr, option 1). Other questions, and answered ones, do not count. Not inherited.
4. **Assigned**: it has an assignee (claim leases, TCK-6whs, change only this line).

The status is not part of the rule beyond "open": `next` and `ready` pick from one column, `todo` by default, `--status` for another, in board order. So the first row of `ready` is what `next` hands out. A parent with open children is ready like any other ticket (as `next` does today).

## Contract

- `ticket ready`: `# Ready · <status> · N of M`, then the `ticket list` table in board order, no limit. None: `ready: nothing — …` with `next`'s wording. Exit 0.
- `--explain` adds `# Deferred · N` and `- <ID> · <reasons, joined by "; "> · <title>` per deferred ticket, board order.
- `--json` (with or without `--explain`): `{status, ready: [list rows], deferred: [{id, title, reasons}]}`. A reason is `{kind: "blocked", blocker, via}` (`via` = the ancestor or null), `{kind: "question", question}` or `{kind: "assigned", assignee}`.
- `next`: skips by the rule; the note names every reason; `skipped` items gain `reasons` (`open_blockers`/`assignee` stay).
- `next --claim` and `next --stream --claim` re-check reasons 1-3 inside the claim's transaction, so a blocker or blocking question that lands after the scan is a lost claim.
- `next --stream`: an open blocking question on the current ticket answers nothing, `data.reason: "question"`, `data.questions`.
- `plan`: items gain ` · waiting on blocking question <qid>`; `--json` rows gain `blocking_questions`; `blocked_by` includes inherited blockers (shown as `B (via P)`).
- No schema change. `task <ID> claim` is unchanged: naming a ticket is deliberate.

## Tests

Store truth table (unblocked, AND, done / canceled / deleted blocker, related only, ancestor, family exclusion, closed ancestor, question kinds, assigned); one check that `next`, `ready` and `plan` agree; CLI output, goldens and JSON; claim re-check; racing claims.
