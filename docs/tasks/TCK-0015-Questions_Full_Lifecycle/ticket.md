---
id: TCK-0015
title: 'Questions: full lifecycle'
status: done
theme: comments-questions
release: 2
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T07:45:00Z
closed: 2026-08-25T07:45:00Z
status_changed: 2026-08-25T07:45:00Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T07:45:00Z
revision: 689f52c53f354dcf
blocks: [TCK-0027]
related: []
parent:
---

# Description

The agent↔human dialogue core, per SPEC §4.3 (ratified Q-008): `status:
open|answered|resolved`, suggestions with approval flags, free-form
`answer{date,text}`. CLI: `question add` (JSONL batch from stdin), `list`
(`--status` filter, `open` default), `answer --text`, `approve --suggestion N`,
`resolve`. The `questions.md` mirror view (TCK-0010's renderer) becomes real.

## Scope

- Question/suggestion storage (TCK-0002 schema), global id counter (`q-000045`).
- `question add`: one JSON object per stdin line; partial batch = all-or-nothing
  per line (valid lines land, invalid line aborts with row number).
- Lifecycle transitions incl. guards (`resolve` only from `answered`).
- `questions.md` render (generated view, header marker, statuses/suggestions/answer).

## Acceptance

- `add` accepts the concept's exact shape: `{"question":"…",
  "suggestions":[{"text":"A"},{"text":"B"}]}` (suggestions optional).
- approve or answer → `answered`; resolve → `resolved`; resolve on `open` errors
  with explanation (answer or approve first).
- `question list --status open` output is the agent's checklist: id + text + hint
  of suggestion count.
- Invariance: question ops never touch document hashes or mirror files except
  `questions.md` regen.
