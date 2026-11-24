---
id: TCK-01fd

title: 'Streams: one word for the parallel work plan (drop "plan")'

status: done
closed: 2026-11-24T22:19:56Z
status_changed: 2026-11-24T22:19:56Z

theme:

release:

created: 2026-11-24T05:41:47Z

blocks: []

related: []

parent:

rank:
---

# Description

The app uses two words, *plan* and *stream*, for one feature. Agents already use "plan" for their own plan (`/plan`, a build plan, the technical plan in a spec), so `ticket plan` is ambiguous. Use only **stream** (work stream) in the CLI, the web UI, the API, the skill and the docs.

- A plan is the container and streams are its lanes, but a project has exactly one, unnamed plan: the container word adds nothing.
- The CLI mixes them: `ticket plan claim <stream>`, but `next --stream S`.
- "Plan" stays where it means the agent's own plan: the skill's "technical plan" and "the plan in `spec set`", the briefing's "`spec append` for plan notes".

Behavior does not change: same states, claims, validation and `next --stream` rules.
