---
id: TCK-793n
was: TCK-0067

title: MCP server over the existing cores

status: canceled
closed: 2026-11-14T17:56:36Z
status_changed: 2026-11-14T17:56:36Z

theme: agent-integration

release:

created: 2026-08-28T09:14:54Z

blocks: []

related: []

parent:

rank:
---

# Description

Every competitor agents integrate with ships MCP; ticket has CLI + skill install but no MCP surface (SYNTHESIS #20). Agent harnesses auto-wire MCP servers, and the parity already exists: HTTP handlers call the same *_with cores.

**Add**: a stdio MCP server with ~6 minimal tools (list_ready, get_task, create_task, update_status, add_question, answer_question) and a tool-count profile env like task-master's TASK_MASTER_TOOLS=core|standard|all. Strictly additive — the frozen CLI tree is untouched; reuse the parity-harness test pattern.


## Closed 2026-11-14 — won't do
Research refresh (research/reports/SYNTHESIS.md §5): the CLI + skill + instructions is the integration; Trekker removed its MCP server, Linear users ask for a CLI. Revisit only if a harness can't drive a CLI.
