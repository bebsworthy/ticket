---
id: TCK-2h35

title: 'Status brief — "since the last brief" summary for a project or theme'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: agent-integration

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-sscm]

parent:

rank: 5668864
---

# Description

## Why

Humans want a short written status (done, in progress, blocked, next) for themselves or to paste elsewhere; agents are often asked for exactly this and assemble it by hand from several commands.

## Source

ppm-lite IDEA-105 Live Status Brief Composer (fixed sections: health, completed since last brief, blockers, next; history of prior briefs gives the "since" baseline), IDEA-048 Structured Project Update Posts, IDEA-055 Issue Handoff Brief (ticket already has the single-ticket brief) — `~/wip/ppm-lite/ideas/`.

## Rough implementation in ticket

- `ticket brief [--theme T] [--since <ref|date>]` printing markdown sections: done since, doing (with assignee), blocked (with open blockers), next (top of todo / ready), open questions waiting on the human.
- Reuses the changes-since core and the `next` ordering; no AI in the binary — it's deterministic assembly; an agent can edit the prose.
- SPA: a "Copy status brief" command in the palette.

## Benefits

- **Human:** a paste-ready status in one click.
- **Agent:** a compact, consistent way to report progress at the end of a session.
