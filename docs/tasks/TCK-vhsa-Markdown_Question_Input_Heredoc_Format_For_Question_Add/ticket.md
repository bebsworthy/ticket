---
id: TCK-vhsa

title: 'Markdown question input — heredoc format for question add'

status: backlog
closed:
status_changed: 2026-11-14T18:43:50Z

theme: cli

release:

created: 2026-11-14T18:43:50Z

blocks: [TCK-1fxx]

related: []

parent: TCK-1hys

rank: 1818624
---

# Description

`ticket task <ID> question add` accepts markdown on stdin (quoted heredoc: no shell or JSON escaping):
```
---
default: 1
blocking: true
---
# One-line question

Context until the first ##: why, what was found, links, mermaid, images.

## Option title (recommended)
Free markdown: explanation, tradeoffs, a table, a diagram — whatever explains it.
```
- `#` starts a question (several per call = the batch); `##` an option; context and option bodies use `###`+ freely (only `#` and `##` are structure; a stray one warns).
- Fence-aware parsing (CommonMark fences: a `##` or `---` inside a code/mermaid block is content). Errors name the line.
- Local image paths (`![](./x.png)`) upload as ticket assets (TCK-0086) and the link is rewritten; URLs untouched.
- Warn (never refuse) on empty context or an option with no detail.
- JSONL stays accepted (first non-space char `{`); help and skill lead with markdown.
