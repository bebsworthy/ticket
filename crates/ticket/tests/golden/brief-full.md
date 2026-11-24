# Brief · TCK-pca9 — Markdown output contract and list

theme: cli · release: 1 · created 2026-08-21 · modified 2026-08-22 09:15
revision: 1e548931ccbb2962 · mirror: docs/tasks/TCK-pca9-Markdown_Output_Contract_And_List/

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

## Open questions

## q-vyvtrye · open

Group words or plain values for --status?

- [ ] Group words (open|closed)
- [ ] Plain values only

## q-e8znthp · open

Truncate link titles at 40 chars?

## Answered questions

## q-rw5n2gz · answered

Show the spec hash?

- [x] Yes, show it
- [ ] No, JSON only

> **Answer** (2026-08-22 11:00): Yes — 8 hex chars, same as the revision prefix.

resolved questions: q-09x2c57

## Links

blocks: TCK-wjkg (Ticket CRUD and lifecycle), TCK-z3zt (Init and project registry)
blocked-by: TCK-y35y (Rust workspace and CLI scaffold)
related: TCK-pds6 (Content commands for desc and spec)

## Open comments

> "Stable"  (L2-C1 → L2-C7 · @091a · drifted=false)

say 40 chars here, not 30  · open · 2026-08-22 10:00

## Reporting back

- start: `ticket task TCK-pca9 move doing`
- ask: `ticket task TCK-pca9 question add` (markdown on stdin — `question template` shows the form); `question resolve <qid>` after acting on an answer
- record: `ticket task TCK-pca9 spec append` for plan notes
- report: `ticket task TCK-pca9 report set` (`report template` shows the form): result, decisions, left out, checked
- finish: `ticket task TCK-pca9 move done`
