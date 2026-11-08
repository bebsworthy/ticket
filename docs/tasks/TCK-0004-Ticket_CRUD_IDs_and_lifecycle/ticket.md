---
id: TCK-0004
title: 'Ticket CRUD, IDs and lifecycle'
status: done
theme: cli
release: 1
created: 2026-08-24T18:00:00Z
modified: 2026-08-24T20:20:17Z
closed: 2026-08-24T20:20:17Z
status_changed: 2026-08-24T20:20:17Z
history:
- todo@2026-08-24T18:00:00Z
- done@2026-08-24T20:20:17Z
revision: cafb0e48ab9cb0d9
blocks: [TCK-0005, TCK-0006, TCK-0007, TCK-0009, TCK-0015, TCK-0016, TCK-0029]
related: []
parent:
---

# Description

The heart of M1: `task new / show / update / move / edit / delete / restore` with
per-project monotonic IDs, all metadata fields, free-form status transitions with
automatic `closed_at`, soft delete, and the mutation feedback output agents verify
against. Content fields (description/spec) have dedicated commands (TCK-0006) and are
deliberately excluded from `update`.

## Scope

- `task new <title> [--status] [--theme] [--release]` → allocates ID, prints it.
- `task <ID> update` (stdin JSON merge-patch) for: title, status, theme, release.
- `task <ID> move <status>`; `task <ID> edit` ($EDITOR on description, TTY only).
- `task <ID> delete` (soft) / `restore`; `--purge` behind typed confirmation.
- ID allocation: counters table inside the insert transaction.
- All writes: update `modified_at`, recompute hashes/revision (TCK-0005), trigger
  mirror regeneration (TCK-0010 — wired once that lands).

## Acceptance

- IDs strictly sequential per project from `TCK-0001`; gaps never backfilled
  (counter survives crash + delete; purge does not free the number).
- `update` merges only whitelisted fields; unknown keys → error naming them;
  invalid theme/status/release → validated before write.
- Status → Done/Canceled sets `closed_at`; leaving Closed clears it; any→any allowed.
- delete hides from list/show; `--all` reveals; restore returns exact prior state.
- Every mutation prints the updated ticket (markdown) or envelope (JSON).
