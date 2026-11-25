---
id: TCK-xrwq

title: 'Documents: create a markdown file in the web UI'

status: done
closed: 2026-11-25T03:58:16Z
status_changed: 2026-11-25T03:58:16Z

theme: web-ui

release:

created: 2026-11-24T21:40:02Z

blocks: []

related: []

parent: TCK-z6jt

rank:
---

# Description

## What

Create a markdown document from the documents view: choose a folder and a name, then write in the same editor as an existing file.

## Rules

- The same limits as editing: `.md` only, inside the project, not in the task dir, `.ticket/` or `.git/`.
- Refuse a path that exists (no overwrite), one git ignores and one the exclude list hides: the new file would not appear in the tree.
- Missing parent folders are created. Nothing is written when the request is refused.

- Agent instruction files (`CLAUDE.md`, `AGENTS.md`, `.claude/skills/**`) may be created like any other document (q-j4a3spb on TCK-pk5y).
