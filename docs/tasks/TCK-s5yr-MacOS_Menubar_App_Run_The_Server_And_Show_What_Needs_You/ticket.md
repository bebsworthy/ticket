---
id: TCK-s5yr

title: 'macOS menubar app: run the server and show what needs you'

status: done
closed: 2026-11-23T13:08:36Z
status_changed: 2026-11-23T13:08:36Z

theme: core

release:

created: 2026-11-23T09:04:51Z

blocks: []

related: [TCK-r08t, TCK-vrm8]

parent:

rank:

assignee: claude-orchestrator
---

# Description

## Problem
On a Mac the web UI only exists while a terminal runs `ticket serve`. And when an agent asks a question, nothing shows it unless the right project's tab is open: with several registered projects, questions wait unseen.

## Wanted
A small menubar app for macOS that keeps the server running and shows, across all projects, what needs the human.

### v1
- **Server control:** start, stop, restart, restart after a crash. Settings: start the server at login, open the app at login, stop the server when quitting the app. Shows running / stopped / failed, with the reason (port in use, binary not found). Detects a `ticket serve` started by hand and uses it instead of fighting for the port.
- **Status icon:** the menubar icon shows running, starting or stopping, stopped, failed, and a newer binary; see the spec.
- **Needs you:** a badge with the number of questions to decide across all projects. The menu lists them by project; a click opens `/:code/q/:qid`.
- **Project launcher:** every registered project with its open and doing counts; a click opens its board.
- **Stale server:** "the installed binary is newer than the running server. Restart?", which comes up after every `just install`.

### Later (own tickets)
- Native notifications, opt-in (decided: not in v1).
- Doing tickets with assignee and age, across projects.
- Quick capture: a global hotkey, title and project, filed as `idea`.
- Global jump: an id or a title from anywhere.
- Approving a short question's suggestion from the menu.

## Out
A board or editor in the popover, access from a phone (TCK-vrm8), self-update, Linux and Windows.

## Depends on
- TCK-s46e: an always-on server makes the cross-site hole permanent.
- TCK-ej25: a login item has no project directory to start in.
- TCK-st5d: cross-project questions; the badge is its second client.
