# Spec — Init, project registry and resolution

Reference: SPEC §5.1 (config.toml), §5.3 (registry), §8 (init rules).

## Init decision table (SPEC §8, implemented literally)

```
resolve --path (default '.') → canonicalize
if path == home_dir()                     → Err(Invalid, "refusing home directory")
read  <path>/.ticket/config.toml if present
  ├─ absent:  validate shortcode charset + task_dir inside path
  │           create .ticket/, write config.toml, Store::open (creates schema),
  │           create task_dir (mkdir -p), register → ok
  ├─ present & shortcode+task_dir match   → ensure registered (add if missing) → ok
  │           (this is the fresh-machine re-register path)
  └─ present & mismatch (shortcode or task_dir differ)
              → Err(Conflict, details of existing config vs request)
registry shortcode already bound to another path → Err(Conflict)
```

Config write is create-only or no-op — never rewritten by init once it exists.

## Registry

`~/.config/ticket/projects.toml` (XDG-ish; on macOS still use this path for
consistency with SPEC — single documented location):

```toml
[[project]]
shortcode = "TCK"
path = "/Users/boyd/wip/ticket"
task_dir = "/Users/boyd/wip/ticket/docs/tasks"
registered_at = "2026-08-24T18:00:00Z"
```

- Load/save with comments preserved where feasible (`toml_edit` if manual edits
  matter; plain `toml` acceptable v1).
- `project unregister TCK` removes the registry entry only (files untouched);
  `project register <path>` adopts an existing `.ticket` after validating config.
- `project list` → markdown table (shortcode, path, #tickets); `project show` →
  config + counts.

## Resolution order

1. `--project CODE` → registry lookup → error with `project list` output if unknown.
2. `TICKET_PROJECT` env → same.
3. Walk up from CWD until a directory containing `.ticket/config.toml` is found.
4. Else: fail with exit 1, list registered projects, hint at `ticket init`.

Return `ResolvedProject { shortcode, root, task_dir, store }`; cache per process.

## Edge cases

- Symlinked CWD: canonicalize before walking (avoid double-registering aliases).
- task_dir validation: canonicalize `<path>/<task_dir>` must start with
  canonicalized `<path>` + separator (SPEC §5.3/Q-032 rule).
- Two projects, same task_dir path via symlinks → the canonical check catches it.
- `init` non-interactive always; no prompts (prompts belong to skill install only).

## Tests

- Each row of the decision table, including "config exists, registry missing" and
  "registry exists, config missing" (points at `project register`).
- Home refusal on `~`, `~/.`, and an explicit home path string.
- Walk-up resolution from nested dirs; failure message includes candidates.
