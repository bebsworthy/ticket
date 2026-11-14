---
id: TCK-793n
was: TCK-0067

title: MCP server over the existing cores

status: idea
closed:
status_changed: 2026-08-28T16:59:25Z

theme: agent-integration

release:

created: 2026-08-28T09:14:54Z

blocks: []

related: []

parent:

rank: 1474560
---

# Description

Every competitor agents integrate with ships MCP; ticket has CLI + skill install but no MCP surface (SYNTHESIS #20). Agent harnesses auto-wire MCP servers, and the parity already exists: HTTP handlers call the same *_with cores.

**Add**: a stdio MCP server with ~6 minimal tools (list_ready, get_task, create_task, update_status, add_question, answer_question) and a tool-count profile env like task-master's TASK_MASTER_TOOLS=core|standard|all. Strictly additive — the frozen CLI tree is untouched; reuse the parity-harness test pattern.
