---
id: TCK-yj16

title: 'Link query language — traverse blocks/parent/related with depth and path output'

status: done
closed: 2026-11-25T23:44:27Z
status_changed: 2026-11-25T23:44:27Z

theme: search

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-adk5, TCK-f0k4, TCK-p3gf, TCK-sc5p]

parent:

rank:
---

# Description

## Why

Today `list` filters on fields and `search` on text, but nothing answers graph questions: "everything under this feature, as a tree", "what transitively blocks X that is still open", "todo tickets with no open blocker touched this week". Agents reconstruct these by chaining several `task <ID>` calls. ppm-lite's best built feature is a small text query language that does exactly this, and the design chats there show a clear preference for typed queries over filter-chip builders.

## Source

ppm-lite PPMQL — `~/wip/ppm-lite/packages/ppmql/src/index.ts` (parser, compiler, autocomplete, ~1660 lines), spec `~/wip/ppm-lite/docs/features/graph-query/ppmql.md`, executor `apps/api/src/domain/graph/domain-graph-query.service.ts`. Follow-on ideas: IDEA-029 (autocomplete + lint), IDEA-084 (empty-state recovery), IDEA-089 (query explain & fix panel), IDEA-073 (recent queries).

Shape: `[FROM <expr> | #ID] (TRAVERSE rel[,rel] [WHERE expr] [DEPTH n])* [WHERE expr] [KEEP FINAL|PATHS|MATCHES]`, with `AND/OR/NOT`, `IN [...]`, `CONTAINS`, `HAS rel(expr)` (filter on a neighbour without moving), `NOW-7D` relative dates. KEEP picks list vs tree vs subgraph output.

## Rough implementation in ticket

- A parser in a new core module; relation words are fixed for ticket (`blocks`, `blocked_by`, `related`, `parent`, `children`), fields are the ticket columns (status, theme, release, assignee, created/modified/status_changed).
- Execution: resolve the anchor set with SQL (store helpers), then BFS over the link tables in memory — projects are small. `CONTAINS` can ride FTS.
- Surfaces: `ticket list --query '…'` (or `ticket query`), markdown table for FINAL, indented tree for PATHS; `--json` returns nodes + edges. Server: `?query=` on `/api/tasks`; the board filter bar accepts the same text; saved queries could later become board views.
- Errors carry a character position; an empty result can say which clause emptied it (the IDEA-089 "explain" idea).

## Benefits

- **Agent:** one call for dependency/hierarchy questions instead of N; precise context gathering before starting work; `ticket ready` (TCK-sc5p) becomes a named query.
- **Human:** the same expressions in the board filter and in the CLI; shareable as text in a comment or URL.
