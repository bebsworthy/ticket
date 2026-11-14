---
id: TCK-5kha

title: 'Artifacts with the ticket — store and nudge agreed mockups, diagrams and decisions'

status: backlog
closed:
status_changed: 2026-11-14T19:00:32Z

theme: agent-integration

release:

created: 2026-11-14T19:00:32Z

blocks: []

related: [TCK-1fxx, TCK-2fpe, TCK-7v8m, TCK-hg07]

parent:

rank: 4546560
---

# Description

**Problem.** Designs get agreed in conversation (a mockup, a diagram, a decision table) and never reach the ticket: TCK-7v8m's agreed question-page mockup existed only in a chat widget until the user noticed. The implementer later works from prose and re-derives (or misremembers) what was agreed. Assets exist (`ticket task <ID> asset add`, TCK-0086–0088) but nothing tells the agent to use them, and they handle non-image artifacts poorly.

## Nudge (agent side)
- Skill rule: **when the human agrees a mockup, diagram, schema, sample output or any artifact, attach it to the ticket in the same turn** (`asset add`, with a caption saying what was agreed and when) **and link it from the description or spec**. Superseded versions stay attached but the link points to the agreed one.
- Prefer source over pictures: the HTML/SVG/mermaid source of a mockup (reviewable, diffable), plus a screenshot if useful.
- `brief` lists the ticket's assets with captions, so the implementer sees the agreed artifacts.
- Possibly a `asset add` hint when a spec mentions "mockup"/"diagram" but has no asset (cheap heuristic; optional).

## Gaps found attaching the first one (2026-11-14)
- `.html` was stored as `application/octet-stream`; detect common text types (html, svg, md, json, mermaid `.mmd`).
- The printed `reference:` is always image syntax `![…](…)`; for non-images it should be a link `[…](…)`.
- The web UI should preview artifacts: images inline (exists), HTML in a sandboxed iframe (no scripts, no same-origin), SVG as `<img>`, mermaid via TCK-hg07, others as download.

## Done when
An agent following the skill attaches an agreed artifact unprompted; the detail page shows it; `brief` mentions it; HTML/SVG get correct types and previews.
