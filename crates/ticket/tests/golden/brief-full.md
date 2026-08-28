# Brief · TCK-0006 — Markdown output contract and list

theme: cli · release: 1 · status: todo · created 2026-08-21 · modified 2026-08-22 09:15
revision: c5bd04585008fb5e · mirror: docs/tasks/TCK-0006-Markdown_Output_Contract_And_List/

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

## q-000001 · open

Group words or plain values for --status?

- [ ] Group words (open|closed)
- [ ] Plain values only

## q-000002 · open

Truncate link titles at 40 chars?

## Answered questions

## q-000003 · answered

Show the spec hash?

- [x] Yes, show it
- [ ] No, JSON only

> **Answer** (2026-08-22 11:00): Yes — 8 hex chars, same as the revision prefix.

resolved questions: q-000004

## Links

blocks: TCK-0002 (Init and project registry), TCK-0003 (Ticket CRUD and lifecycle)
blocked-by: TCK-0001 (Rust workspace and CLI scaffold)
related: TCK-0004 (Content commands for desc and spec)

## Open comments

> "Stable"  (L2-C1 → L2-C7 · @091a · drifted=false)

say 40 chars here, not 30  · open · 2026-08-22 10:00

## Reporting back

- start: `ticket task TCK-0006 move doing`
- ask: `ticket task TCK-0006 question add` (JSONL on stdin); `question resolve <qid>` after acting on an answer
- record: `ticket task TCK-0006 spec append` for plan notes
- finish: `ticket task TCK-0006 move done`
