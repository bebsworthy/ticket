# Spec — Theme registry

Reference: SPEC §4.5.

## Slug derivation

`name.trim().to_lowercase()` → keep `[a-z0-9]+` runs, join with `-`, collapse
repeats, trim `-`. Empty result (e.g. name all punctuation) → error asking for
`--slug`. Explicit `--slug` validated against `^[a-z0-9][a-z0-9-]*$`, max 32 chars.

## Rename semantics

`rename` mutates `name`/`description`/`color` only. Help text states explicitly:
*the slug is the stable identity; to "rename the slug", add a new theme and update
tickets* — this is the rename-safety decision from Q-012, keep it visible.

## Delete guard

```sql
SELECT id,title FROM tickets WHERE theme = ? AND deleted_at IS NULL
```
Non-empty → `Err(Conflict)` listing ids (markdown mode lists them as bullets).
Empty → row deleted. Purged tickets' historical references are irrelevant
(rows gone). Tombstoned tickets still block delete (data comes back on restore).

## Color

Stored as `#rrggbb` (validated); only the web UI consumes it in M3. No color
logic in the CLI beyond validation.

## Seeding

TCK-0002 seeds the nine backlog themes (`core`, `storage`, `cli`, `mirror-sync`,
`comments-questions`, `search`, `web-ui`, `agent-integration`, `quality`) on fresh
projects — `theme list` is never empty, and the Ticket project's own backlog
migrates cleanly (docs/tasks/README.md).

## Tests

- Derivation table (unicode names, punctuation-only, collisions + suggestion text).
- Rename of referenced theme leaves `tickets.theme` untouched and rendering updated.
- Delete guard with mix of live/tombstoned referrers.
