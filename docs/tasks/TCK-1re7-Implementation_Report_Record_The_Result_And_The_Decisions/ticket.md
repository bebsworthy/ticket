---
id: TCK-1re7

title: 'Implementation report: record the result and the decisions taken'

status: done
closed: 2026-11-24T20:51:55Z
status_changed: 2026-11-24T20:51:55Z

theme: agent-integration

release:

created: 2026-11-24T05:39:04Z

blocks: []

related: [TCK-0acv, TCK-6n4p, TCK-gn5g, TCK-msnp, TCK-s19b, TCK-trx1]

parent:

rank:
---

# Description

## From the user (2026-11-24)

> Currently the ticket don't have a way to record the result of the work; Workers have been using questions as record of decision for work already done.
>
> Would it be useful to have a place in the tickets for the implementation agent to record work result with a specific area or format to record decision taken during the implementation instead?
>
> Actual questions that needs an answer would still go to question. Decision would go to the implementation report per ticket and can be reviewed by a reviewer (human or AI).

The feature is generic, not built for one project. The user agreed the direction on 2026-11-24, then the five open points (Decisions below).

## Problem

A finished ticket says what was asked (description) and what was planned (spec), not what happened: which choices the agent made, why, what it left out and what it checked. That ends up in commit messages, chat, scratchpads, or questions that ask the human to approve work already built.

| Where | What was found |
| --- | --- |
| Another project, 203 questions over a week (sorted by hand, ±5) | 44 ask to confirm something already built; 43 were approved as built, and the other changed one detail |
| Same project | 40 of 69 recent done tickets have an empty spec; some questions recorded an approval the human may not have given |
| This repo, 74 tickets done since 2026-11-15 | 50 have an almost empty spec |
| This repo | 16 tickets hold an improvised "As built" section, mostly in the spec; the skill never asks for one |
| This repo, 89 questions (rough text search) | no confirm-after-build question found |

`task <ID> brief` ends with ask, record "plan notes" in the spec, and `move done`. It never asks for the result.

## Decisions (2026-11-24)

| Point | Decision | Question |
| --- | --- | --- |
| Name | `report` | q-19bhqcr |
| Closing evidence | In the report; TCK-s19b keeps only `--reason` | q-7b8nkdw |
| Written while in progress | Yes: appended during the work, tidied before `move done` | q-sr32btc |
| Changed after done | Yes, like the description and spec; git keeps the old text | q-296gfez |
| "Reviewed" mark | Not in the first version; it comes with TCK-msnp | q-0c4cwnn |

## Proposal

A third ticket document, the **report**, beside the description and the spec: asked, planned, happened.

### Commands and format

`ticket task <ID> report get|set|append|template` (`patch` too, once TCK-0acv lands). Free markdown, never validated; `brief` only looks for the Result and Decisions headings. The agreed template ([report-template.md](assets/report-template.md)):

```markdown
## Result
What changed, in a few lines.

## Decisions
### Old layouts stay readable
Chose X over Y because Z. Undo cost: low. Source: my call

## Left out

## Checked
What ran, and what was not covered.
```

- **Order:** the most debatable decision first.
- **Source:** each decision names where it came from: `my call`, a question id, or `told in chat`. A chat instruction shows as the agent's claim, never as an approval by the human.
- **When:** any status accepts writes. The skill asks for decisions as they are taken, a clean-up before `move done`, and handover notes here rather than in a scratchpad.
- **After done:** it stays editable.
- **Short is fine:** a small ticket's report can be one line.

### Question or report

- **Question, before building:** the choice is costly to undo, changes a contract, deletes data, spends money, or contradicts the spec or an earlier answer.
- **Report, after building:** every other choice. "Is what I built OK?" is never a question.

### Review

Human and AI reviewers leave anchored comments on the report, as on a description or a spec. There is no approval per decision. A comment on a wrong choice is the objection; the agent fixes it or asks a question, then closes the comment.

### Reading

- `task <ID>`, the web detail page and search show the report.
- `brief` shows the ticket's own report, and the Result and Decisions of its blockers and children when their reports have those headings (the whole report otherwise).

### Nudges

- `move done` with no report prints an advisory note. It never blocks and never changes the exit code.
- The `brief` footer and the skill ask for the report.

## Out of scope

- A "reviewed" mark (TCK-msnp).
- Project-wide facts (conventions, recurring traps). They belong in the project's docs; a report links to them.
- A gate on done (TCK-6n4p).
- Importing existing "As built" sections.

## Rejected

- **A heading in the spec:** `spec set` overwrites it, plan and fact mix, and its presence cannot be checked or listed.
- **Structured decision records with ids and statuses:** a second question system, when the data shows no need for an approval per decision.
- **Comments as the record:** they must anchor to text that often does not exist.

## Related tickets

- TCK-s19b: shrinks to `--reason`; its closing evidence lives here.
- TCK-gn5g: its "decision" comment tag becomes mostly redundant.
- TCK-trx1: review findings as comments could anchor to the report.
- TCK-msnp: brings the "reviewed" mark.

## Done when

- An agent following the skill writes a report before `move done`, unprompted, and asks no confirm-after-build question.
- A reviewer reads it in the web UI, comments on a decision, and the comment reaches another clone through git.
- A fresh clone rebuilds the report from the mirror.
