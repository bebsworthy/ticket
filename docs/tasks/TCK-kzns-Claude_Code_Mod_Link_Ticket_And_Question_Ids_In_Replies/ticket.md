---
id: TCK-kzns

title: 'Claude Code mod: link ticket and question ids in replies'

status: done
closed: 2026-11-24T07:44:28Z
status_changed: 2026-11-24T07:44:28Z

theme: agent-integration

release:

created: 2026-11-24T06:15:41Z

blocks: []

related: [TCK-9hkw, TCK-ag4w]

parent:

rank:
---

# Description

## Why

Agents name tickets and questions by id in their replies. Opening one meant copying the id into the app, one at a time.

## What

`mods/ticket-links`, a Claude Code mod kept in this repo:

- Whole ticket ids of registered projects and whole question ids in a reply become links to the local app, also when the id is alone in backticks. Code blocks, commands, paths and existing links are left alone.
- A box above the prompt lists the ids of the last reply as links, up to 8; tickets show their title and status.
- A click follows the person's own link setting, in the chat and in the box (decided by the human, 2026-11-24). Right-clicking a ticket link offers "Open in built-in browser".

It only reads from `127.0.0.1:7878`. Its one other reach is the right-click row, which calls the app's browser tools or `open`.

## Limits

- The port is fixed.
- Question ids carry no project, so it reads every question (about 1 MB) at session start and on an unknown id. The lookup route of TCK-9hkw would replace that.
- Nothing is drawn on mobile.
