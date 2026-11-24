---
id: TCK-ma7j

title: 'Definition of ready: default new tickets to backlog; warn when todo has no spec'

status: done
closed: 2026-11-24T09:35:00Z
status_changed: 2026-11-24T09:35:00Z

theme: cli

release:

created: 2026-11-14T19:11:02Z

blocks: []

related: [TCK-9kq8]

parent:

rank:
---

# Description

**Problem.** Tickets land in todo with no spec (2026-11-14: 3 of 10 todo tickets, two of them filed by an agent minutes earlier). Todo should mean "ready to implement".

## Decided (2026-11-14, with the user)
Start with a **warning + strong nudge**, not a block; revisit blocking if the warning gets ignored.

- **Trigger:** any entry into todo with an empty spec — `task new --status todo`, `move todo`, `update {"status":"todo"}`, a board drag/menu move, `order`-driven moves if any. Exit code unchanged (0).
- **CLI reply (strong nudge)**, e.g.:
  ```
  warning: TCK-xxxx is in todo without a spec — todo means ready to implement.
    Write it now:   ticket task TCK-xxxx spec set <<'EOF' … EOF
    Or park it:     ticket task TCK-xxxx move backlog
  ```
  Same in `--json` (a `warnings[]` entry with a kind, e.g. `todo_without_spec`) so agents parsing JSON see it.
- **Web UI:** a toast on the drag/menu move with the same two actions (Write spec · Move to backlog); a "no spec" badge on todo cards that lack one.
- **`next` / `ready` / `plan`:** still return spec-less todo tickets for now, but flag them ("no spec") so an agent picking one up writes the spec first.
- **Skill rule:** create in backlog, write the spec, then move to todo; when the agent picks up a spec-less todo ticket, its first step is the spec.

## Decided: default status → backlog (2026-11-14)
`ticket task new` without `--status` creates in **backlog** (today: todo — the main reason tickets skip the spec). Applies to the CLI, `POST /api/tasks` without a status, and the web composer's default when no lane preset is given (a lane `+` still presets its lane). Help text (`Initial status (default: backlog)`), SPEC §6, goldens and the skill move with it.

## Open
- Whether open questions also make a ticket "not ready": **settled by TCK-sc5p** (q-m2as7pr). Only an open `blocking` question does; a missing spec does not, it is a warning.


Contract: new warning lines on mutation output → goldens/`MD_FMT_VERSION` if goldens cover them; SPEC §6 note; CHANGELOG.
