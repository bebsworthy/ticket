---
id: TCK-5qdz
was: TCK-0004

title: 'Ticket CRUD, IDs and lifecycle'

status: done
closed: 2026-08-24T20:20:17Z
status_changed: 2026-08-24T20:20:17Z

theme: cli

release: 1

created: 2026-08-24T18:00:00Z

blocks: [TCK-33an, TCK-4ab4, TCK-pbqq, TCK-pz89, TCK-s7y9, TCK-v7sq, TCK-zg3w]

related: []

parent:

rank:
---

# Description

The heart of M1: `task new / show / update / move / edit / delete / restore` with
per-project monotonic IDs, all metadata fields, free-form status transitions with
automatic `closed_at`, soft delete, and the mutation feedback output agents verify
against. Content fields (description/spec) have dedicated commands (TCK-v7sq) and are
deliberately excluded from `update`.

## Scope

- `task new <title> [--status] [--theme] [--release]` → allocates ID, prints it.
- `task <ID> update` (stdin JSON merge-patch) for: title, status, theme, release.
- `task <ID> move <status>`; `task <ID> edit` ($EDITOR on description, TTY only).
- `task <ID> delete` (soft) / `restore`; `--purge` behind typed confirmation.
- ID allocation: counters table inside the insert transaction.
- All writes: update `modified_at`, recompute hashes/revision (TCK-s7y9), trigger
  mirror regeneration (TCK-k05c — wired once that lands).

## Acceptance

- IDs strictly sequential per project from `TCK-cwd3`; gaps never backfilled
  (counter survives crash + delete; purge does not free the number).
- `update` merges only whitelisted fields; unknown keys → error naming them;
  invalid theme/status/release → validated before write.
- Status → Done/Canceled sets `closed_at`; leaving Closed clears it; any→any allowed.
- delete hides from list/show; `--all` reveals; restore returns exact prior state.
- Every mutation prints the updated ticket (markdown) or envelope (JSON).
