---
id: TCK-1fxx

title: Skill and template nudges for rich questions

status: backlog
closed:
status_changed: 2026-11-14T18:43:50Z

theme: agent-integration

release:

created: 2026-11-14T18:43:50Z

blocks: []

related: [TCK-5kha]

parent: TCK-1hys

rank: 4243456
---

# Description

- Skill (`crates/ticket/src/skill/SKILL.md`): a question-writing standard with one bad and one good worked example (context, a mermaid diagram or image, options that explain their tradeoffs in prose or a table as fits, recommended, default); when to set `blocking`; how to answer a clarify flag.
- `ticket task <ID> question template` prints the skeleton (or `question add --template`), so the format is one command away.
- `question add` warnings from the input ticket point at the template.
