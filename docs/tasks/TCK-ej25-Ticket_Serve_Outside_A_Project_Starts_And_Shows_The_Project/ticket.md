---
id: TCK-ej25

title: ticket serve outside a project starts and shows the project picker

status: done
closed: 2026-11-23T10:13:07Z
status_changed: 2026-11-23T10:13:07Z

theme: core

release:

created: 2026-11-23T08:57:10Z

blocks: [TCK-s5yr]

related: [TCK-nmah, TCK-s46e, TCK-st5d]

parent:

rank:

assignee: claude-orchestrator
---

# Description

## Problem
`ticket serve` run outside a project exits 1 ("no Ticket project found"), although a running server serves every registered project. The startup check is a leftover from the single-project server: since TCK-nmah every project-scoped URL names its project and there is no default.

This blocks running the server from anywhere that has no working directory of its own: a macOS login item, a launchd agent, a menubar launcher.

## Wanted
Plain `ticket serve`, no new flag:

| Started | Result |
|---|---|
| Inside a project (worktree rules unchanged) | As today: that project is `served`, `/` redirects to its board, an unregistered project still works |
| Outside any project | Starts. `/api/health` answers `served: null`; `/` shows the project picker, with its existing `ticket init` hint when nothing is registered |
| `--project` / `TICKET_PROJECT` naming an unknown code | Error, exit 1 (unchanged) |
| A project is found but cannot be opened (bad config, storage or schema error) | Error, exit 1 (unchanged) |

## Out
The menubar app, a launchd service command, cross-project questions (TCK-st5d), `Host`/`Origin` checks on the server.
