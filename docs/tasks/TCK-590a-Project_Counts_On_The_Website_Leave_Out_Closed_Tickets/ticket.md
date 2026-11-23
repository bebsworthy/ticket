---
id: TCK-590a

title: Project counts on the website leave out closed tickets

status: done
closed: 2026-11-23T17:34:04Z
status_changed: 2026-11-23T17:34:04Z

theme: web-ui

release:

created: 2026-11-23T17:22:18Z

blocks: []

related: []

parent:

rank:

assignee: claude-orchestrator
---

# Description

## Problem
The project switcher (`BRL · 325`) and the project picker on `/` ("325 tickets", "Serving TCK · 242 tickets") count every live ticket, closed ones included. The number says how old a project is, not how much is left to do.

## Wanted
Both show the open tickets only (idea, backlog, todo, doing). `ticket project list` keeps its `tickets` column: the CLI's markdown is a frozen contract, and the total is still what it names.
