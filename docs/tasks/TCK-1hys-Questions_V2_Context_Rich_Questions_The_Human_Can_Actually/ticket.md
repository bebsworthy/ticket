---
id: TCK-1hys

title: 'Questions v2 — context-rich questions the human can actually decide'

status: done
closed: 2026-11-16T18:38:24Z
status_changed: 2026-11-16T18:38:24Z

theme: comments-questions

release:

created: 2026-11-14T18:43:27Z

blocks: []

related: [TCK-3q0b]

parent:

rank:
---

# Description

Questions are ticket's most original feature; lean into it. Today the human often can't decide from a question alone: the inbox shows only the ticket title, the question is one string, suggestions are terse `{text}` one-liners that explain nothing, and the only way to ask for more is a free answer or taking it back to the agent in chat. The format is the cause: JSON-on-stdin with markdown inside it is painful to produce (shell + JSON + code-fence + mermaid escaping), and the skill's only example is `"Use A or B?"`.

## Decisions (2026-11-14, with the user)
- **Input:** markdown via a quoted heredoc. `#` = a question (one line, shown in lists), body until the first `##` = context, `##` = an option (`(recommended)` suffix = the flag), the option body is free markdown (no structural sub-sections — tradeoffs, tables, diagrams are the agent's call), optional front matter (`default`, `blocking`). Several `#` = several questions in one call. JSONL stays accepted (leading `{`).
- **Rich content:** markdown, mermaid and images everywhere markdown renders; local image paths upload as ticket assets.
- **Missing context → warn only**, never refuse.
- **Clarify = a flag** on an open question with an optional human note ("clarify why this and that"), not a new status. The agent answers it by editing the question in place (TCK-sydn) and the flag clears.
- **No pros/cons structure:** an option is a title + free markdown. A pros/cons list or table is ordinary markdown the agent may write; nothing parses or lays it out specially.
- **UI:** keep the full-page questions list; add a full-page single-question view with quick prev/next.

## Children
Model → input format → skill nudges; rendering; UI; clarify loop. TCK-h33c (questions.md git conflicts) must land before the model change.

## Landing order and shared numbers (cross-spec review 2026-11-16)
Order: TCK-97av → TCK-hg07 (independent, any time) → TCK-vhsa → TCK-sydn → TCK-6cbv → TCK-1fxx → TCK-7v8m (links encode it).
- Storage: 97av = schema 19 (incl. `questions.multiple`), sydn = 20, 6cbv = 21 (append-only; renumber if the order changes).
- Event format (q-h1bes6t, decided 2026-11-16): `LOG_VERSION` 2, introduced by 97av. This build writes **every** new line as v2 (comments and plain questions too) and still reads v1. Existing v1 lines are never rewritten: each event keeps its own `v`, which is part of the eid preimage, so old lines stay byte-identical with their eids; backfill keeps writing v1 (reproducible eids). No per-line version selection. Older binaries treat any ticket touched after the upgrade as a conflict (CHANGELOG upgrade note). sydn/6cbv ops are v2; the epic ships in one release — if it doesn't, later ops become v3.
- Shared question body (`QuestionBody`, 97av): `text, context?, suggestions, recommended?, default?, blocking?, multiple?` — `multiple` (q-mrbd2rx) is a JSONL key, a JSON view bool, front matter in vhsa; 6cbv's approve replaces on single-choice questions and adds on multiple ones (`unapprove [N]`); 7v8m toggles per option on multiple questions.
- Editing (q-5eq4p1a): `question edit` works on open and answered questions; changed options (or `multiple`) clear approvals and the status is recomputed; resolved is refused.
- `MD_FMT_VERSION`: each commit that moves markdown goldens bumps it in the same diff (one ticket = one bump; no sharing across commits).
- Validation lives once: vhsa factors `question_from_input` out of 97av's JSONL parser; `question edit` (sydn) reuses the same front-ends with exactly one `#`.
- The SPA clarify wiring is minimal in 6cbv; 7v8m's shared `QuestionDecision` component replaces it.
