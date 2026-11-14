---
id: TCK-na6a
was: TCK-0003

title: 'Init, project registry and resolution'

status: done
closed: 2026-08-24T18:41:08Z
status_changed: 2026-08-24T18:41:08Z

theme: core

release: 1

created: 2026-08-24T18:00:00Z

blocks: [TCK-5qdz, TCK-9864s, TCK-hp54]

related: []

parent:

rank:
---

# Description

Project lifecycle: `ticket init` with the full idempotency rules and home-directory
refusal (SPEC §8), the global registry at `~/.config/ticket/projects.toml` (SPEC
§5.3), and project resolution used by every other command (CWD walk-up, `--project`,
`TICKET_PROJECT`). Also the `project list|show|register|unregister` subcommands.

## Scope

- `ticket init <shortcode> [--path] [--task-dir]`: rules 1–4 of SPEC §8 exactly.
- Registry read/write (TOML), unique shortcodes, register-on-init.
- Resolution: walk up from CWD to nearest `.ticket/config.toml`; overrides; errors
  listing candidate projects when resolution fails.
- `ticket project` subcommands; `unregister` never touches files on disk.

## Acceptance

- init on fresh dir creates `.ticket/{config.toml,ticket.db}` + `task_dir`, registers,
  exits 0; re-run is a no-op exit 0; mismatched shortcode/task-dir/registered-path
  fails with a precise message and mutates nothing.
- init with `--path ~` (or any path resolving to the home dir) fails.
- Resolution works from any subdirectory of a project; `--project` wins over CWD.
- Shortcode charset enforced `[A-Z][A-Z0-9-]{1,9}`; duplicate registration refused.
