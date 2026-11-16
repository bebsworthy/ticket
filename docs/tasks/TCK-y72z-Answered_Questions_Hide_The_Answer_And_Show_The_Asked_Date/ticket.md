---
id: TCK-y72z

title: Answered questions hide the answer and show the asked date

status: todo
closed:
status_changed: 2026-11-16T20:06:49Z

theme: web-ui

release:

created: 2026-11-16T20:06:49Z

blocks: [TCK-3q0b]

related: []

parent:

rank: 65536
---

# Description

**Bug, seen 2026-11-16** on `/BRL/q` → Answered tab, question q-p57x828 (BRL-zj53).

- **The answer is never shown.** The card lists the three options, but the answer (`answer.text` = "User (2026-11-13): Only the owner's own phone for now.") appears nowhere, and no option is marked approved (all `approved: false`).
- **The wrong date.** The card reads "answered 2026-10-23". That is the question's asked date; `answer.date` is 2026-11-13.

## Fix
- An answered card shows the outcome under the question: the approved option(s), or the free-text answer quoted, plus a note if one exists.
- The date shown is `answer.date` ("answered 2026-11-13"). The age column for answered questions counts from the answer, not the ask.
- The same applies to the full page and the ticket's Questions tab (`QuestionDecision.svelte`).

TCK-3q0b redesigns this tab as "Waiting on agent". This fix is small and lands first; 3q0b keeps the behaviour.

## Tests
- vitest: a free-text-answered and an approved-option question both render their outcome and `answer.date`.
- Playwright: a hermetic project with one answered question shows the answer text on `/:code/q` (Answered).
