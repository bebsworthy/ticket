# Brief · TCK-hytk — Markdown output contract and list

theme: cli · release: 1 · created 2026-08-21 · modified 2026-08-22 10:00
revision: d3a58c9a55ed899b · mirror: docs/tasks/TCK-hytk-Markdown_Output_Contract_And_List/

## Description

The agent-facing markdown contract: `task show`, `ticket list`, and the shared rendering rules.

Stable section order, always-visible ID, token-lean tables.

## Spec

Plan line 01
Plan line 02
Plan line 03
Plan line 04
Plan line 05
Plan line 06
Plan line 07
Plan line 08
Plan line 09
Plan line 10
Plan line 11
Plan line 12

## Report

Handover: the list is next.

## Open questions

## q-0p0ty4j · open

Group words or plain values for --status?

- [ ] Group words (open|closed)
- [ ] Plain values only

## q-gzrs4ez · open

Truncate link titles at 40 chars?

## Answered questions

## q-0m429kg · answered

Show the spec hash?

- [x] Yes, show it
- [ ] No, JSON only

> **Answer** (2026-08-22 11:00): Yes — 8 hex chars, same as the revision prefix.

resolved questions: q-j7mkp9q

## Parent

TCK-gcmr · Links between tickets · status: backlog

## Reports from linked tickets

### TCK-cmqh · Rust workspace and CLI scaffold · todo

## Result
The CLI runs.

## Decisions
### clap, not a hand-written parser
It writes the help. Undo cost: low. Source: my call

### TCK-zxry · Content commands for desc and spec · done

One line is enough.

## Links

blocks: TCK-pjeg (Ticket CRUD and lifecycle), TCK-tmhm (Init and project registry)
blocked-by: TCK-cmqh (Rust workspace and CLI scaffold)
related: TCK-zxry (Content commands for desc and spec)
parent: TCK-gcmr (Links between tickets) · children: TCK-zxry (1/1 done)

## Open comments

> "Stable"  (L2-C1 → L2-C7 · @091a · drifted=false)

say 40 chars here, not 30  · open · 2026-08-22 10:00

## Reporting back

- start: `ticket task TCK-hytk move doing`
- ask: `ticket task TCK-hytk question add` (markdown on stdin — `question template` shows the form); `question resolve <qid>` after acting on an answer
- record: `ticket task TCK-hytk spec append` for plan notes
- report: `ticket task TCK-hytk report set` (`report template` shows the form): result, decisions, left out, checked
- finish: `ticket task TCK-hytk move done`
