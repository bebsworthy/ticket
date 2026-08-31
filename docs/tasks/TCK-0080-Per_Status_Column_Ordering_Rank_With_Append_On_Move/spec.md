## Problem

The intrinsic priority sort (TCK-0041) and the version/release grouping lens (TCK-0059) don't
match how the project is run — view complexity without benefit. Wanted instead: **manual
ordering inside each status column**, a property of the column (status), not of the ticket.

## Decisions of record (q-000017…q-000021, answered 2026-08-30)

1. **Rank is mirrored in a dedicated ordering file** — not per-ticket frontmatter, not
   DB-only (q-000017).
2. **The `priority` field is removed entirely** — field, CLI surface, API, mirror line,
   board sort toggle (q-000018; data loss of set values accepted).
3. **Closed columns (done, canceled) sort by `closed_at` desc** — no rank (q-000019).
4. **Board-only ordering in v1** — no CLI rank affordance (q-000020).
5. **Theme grouping lens stays; the release/version lens is removed** (q-000021).

## Ordering semantics

- Each open column (idea, backlog, todo, doing) carries its own order; rank is only
  meaningful within the current status.
- **Move to a status = append after the current last card** (drag onto column, kebab/touch
  menu, `ticket task <ID> move <status>`).
- **Drop between two cards** = midpoint position; drop at top = before the first.
- Concurrent appends tie-break by `num` — deterministic without a write.
- Reopening a closed ticket appends to the target open column.

## Rank representation

Fractional/lexicographic rank (Trello/Linear-style): nullable TEXT column; inserting between
neighbors computes a midpoint key — a reorder writes exactly one row. Re-space when keys
grow. Migration: schema v5 (append-only), `ADD COLUMN rank TEXT`, backfill from `num` per
status (existing boards keep relative order).

## The ordering mirror file (q-000017 design)

Path beside the mirror, e.g. `docs/tasks/_board.md` (name finalized at implementation):
sections per open status, one `- TCK-NNNN` bullet in rank order; closed tickets omitted.

- **DB stays authoritative**; the file regenerates on every rank write — one file rewritten
  per drag, not two ticket files.
- The per-ticket **revision-coverage invariant is untouched** (it governs per-ticket fields;
  this is a separate, file-scoped sync surface — no frontmatter line, no revision slot).
- **Own sync rules**, templated on the per-ticket pattern: content-hash stored in project
  meta; hand-edit with unchanged DB → auto-import (parse order → write ranks, report
  `imported:`); DB also changed → conflict, `ticket sync --keep-file/--keep-db`, lost+found
  archive; unparseable file → conflict. Unlisted/unknown IDs ignored on import.
- Restoring a project from markdown alone **now restores column order** — the point of the
  decision.

## Priority removal (q-000018 blast radius)

- Schema v5 also drops the `priority` column (DROP COLUMN or table rebuild per append-only
  rules); stored values discarded.
- Revision stream: remove the priority slot added in 0.4 → stored revisions change once,
  self-heal (established TCK-0005/0041 pattern).
- Mirror: frontmatter `priority:` line removed; format version moves in the same diff;
  import tolerates-and-drops the line in pre-existing files (never a conflict).
- CLI tree shrinks: `task <ID> priority`, `--priority` on `new`/`list`, and
  `--sort created|priority` go away (`list` returns to `num` order). SPEC §6 + goldens in
  the same diff.
- API: field out of POST/PATCH/responses; `?priority=` filter removed.
- SPA: `priority.ts`, card badge, composer select, detail editor field, board SortMode +
  sort toggle, stale URL/`localStorage` sort keys cleanup.
- SPEC §4.1 (field row + revision stream) and CHANGELOG entry ride along.

## View changes (q-000019, q-000021)

- Closed columns: `closed_at` desc (most recently closed first).
- Grouping lens: `none | theme` only; the release option and its UI go away. The `release`
  field itself stays (metadata + filters unchanged).

## SSE

Rank writes bump `data_version`; a rank-only delta is nameable enough via the ordering file
regeneration or rides the existing `gap` frame (TCK-0073) — boards refetch. No new frame
types anticipated.

## Acceptance

- Drag between cards in a column persists across reloads and across connected boards.
- `move <status>` appends to the bottom of the target column; reopen appends too.
- Closed columns order by `closed_at` desc.
- `priority` absent from CLI tree, API, mirror frontmatter, SPA, and schema; goldens/SPEC
  updated in the same commits.
- `_board.md` (or final name) regenerates on rank writes; hand-edit imports cleanly;
  fresh init from a markdown-only checkout restores order.
- Theme lens works; release lens gone from the UI.
- `just check` green; Playwright green (board e2e updated); `scripts/e2e-loop.sh` green
  (mirror/sync behavior touched).
