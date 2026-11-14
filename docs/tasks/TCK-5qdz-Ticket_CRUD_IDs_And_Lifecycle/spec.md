# Spec — Ticket CRUD, IDs and lifecycle

Reference: SPEC §4.1, §6 (command tree), §10 (counters).

## ID allocation

```
BEGIN IMMEDIATE;
  INSERT INTO counters(name,value) VALUES('ticket',0) ON CONFLICT DO NOTHING;
  UPDATE counters SET value=value+1 WHERE name='ticket' RETURNING value;
  -- format: format!("{:0>4}", n) once n < 10000, else plain digits (width grows)
  id = format!("{SC}-{n}");
  INSERT INTO tickets(... created_at=modified_at=now ...);
COMMIT;
```

Shortcode from resolved project. `task new` accepts `--json` and prints
`TCK-xdmr` alone on stdout line 1 (agents grep it) followed by the full ticket
render in markdown mode.

## update (merge-patch semantics)

- Read stdin fully; `serde_json::from_str::<JsonPatch>` where `JsonPatch` is a
  `Map<String, Value>`; keys outside `{title,status,theme,release}` →
  `Err(Invalid, "unknown field(s): …; content fields belong to desc/spec commands")`.
- `null` value clears optional fields (theme, release). Status/theme validated
  (theme must exist — TCK-hp54 — unless null).
- Apply in one transaction; set `modified_at`; recompute revision (TCK-s7y9);
  mirror regen hook `mirror::regenerate_ticket(&store, &id)` (no-op until TCK-k05c).
- Output: the updated ticket via the renderer (TCK-4ab4), plus a `changed:` line
  listing `field: old → new` for each mutation (agents verify without re-reading).

## move / edit / delete / restore

- `move <status>` = `update {"status": …}`; same output shape. Reopen semantics:
  entering Closed sets `closed_at`; any transition out of Closed clears it.
- `edit`: TTY-gated; writes description via `$EDITOR` temp file; non-TTY →
  exit 2 hint pointing at `desc set` (SPEC §8 prompt policy).
- `delete`: sets `deleted_at`; prints tombstone summary (id, title, dates).
  `--purge`: interactive typed confirmation matching `purge <ID>` exactly
  (`--yes-purge` for scripts); removes row + cascade comments/questions/links +
  mirror dir removal only under purge.
- `restore`: clears `deleted_at` (idempotent error if not deleted).

## show

`task <ID>` renders metadata + description + links + counts of open
comments/questions (renderer contract in TCK-4ab4). `--all` variant on list, not
show. Deleted tickets: show works with a `DELETED` banner.

## Edge cases

- Title change → slug/dir rename concern belongs to mirror (TCK-k05c), not here.
- `update` with empty stdin → error (not a no-op) to catch piping mistakes.
- Timestamp collision: `modified_at` strictly monotonic per ticket
  (`max(now, last + 1s)`) so mtime-based tooling never sees equal values.
- Concurrency: last-write-wins v1 (SPEC §10) — document in `update --help`.

## Tests

- ID sequence under insert failure (rollback does not consume the counter? —
  decide: it may consume; gaps allowed, never reuse. Test documents the choice).
- Merge-patch matrix: each field, nulls, unknown key, wrong types.
- closed_at set/clear across transition pairs; deleted visibility filters.
- `changed:` output stable across runs (golden test).
