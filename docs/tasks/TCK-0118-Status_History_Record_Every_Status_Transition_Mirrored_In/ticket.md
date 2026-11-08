---
id: TCK-0118
title: 'Status history — record every status transition, mirrored in frontmatter (+ git seed)'
status: done
theme: storage
release:
created: 2026-11-08T06:54:27Z
modified: 2026-11-08T07:51:41Z
closed: 2026-11-08T07:51:41Z
status_changed: 2026-11-08T07:51:41Z
revision: 62ffd2d96c0f391a
blocks: [TCK-0119]
related: [TCK-0057, TCK-0108, TCK-0120]
parent:
---

# Description

Nothing records a ticket's past statuses: the `tickets` row keeps only `status_changed_at` (entry into the *current* status, TCK-0108) and `closed_at`. Every earlier transition is overwritten, so cycle time, reopen history, and the history timeline page (TCK-0119) are unanswerable.

## Add

- **Append-only table** `status_history(ticket_id, to_status, at, source)` — new migration in `store/schema.rs`, bump `STORAGE_SCHEMA_VERSION`. The fast read path for the timeline. `from` is the previous row; `source` (cli / api / board / sync-import / backfill) is database-only.
- **Recorded at the same choke point that stamps `status_changed_at`**, so every status-change path is covered: PATCH / board drag, `task update`, `task move`, reopen, bulk moves, `task new` (creation row), and mirror import. A same-status write (rank-only drag, edit) records nothing. Purge deletes the ticket's rows; soft delete keeps them.
- **Read path**: one store query returning transitions for a filtered set of tickets in a single pass (no per-ticket query), plus `GET /api/history` (filters mirror `GET /api/tasks`: `status`, `theme`, `release`, `parent`, `q`, plus a `from`/`to` date range).

## Mirrored in `ticket.md` frontmatter

History is a mirrored, importable, revision-covered field — rebuilding the database from the mirror (fresh clone, `--keep-db`) must not lose it. Cheap: every status change already rewrites `ticket.md` and moves the revision, so the extra line adds no writes, diffs, or embedding churn.

- **Format**: `to_status@timestamp` entries only (`from` is implied by the previous entry; `source` stays database-only), e.g. `history: [idea@2026-10-24T16:26:34Z, todo@…, doing@…, done@…]`. Check whether the frontmatter parser takes a block list (one entry per line → clean one-line diffs on append) before settling on flow vs block form.
- **Additive, no `MD_FMT_VERSION` bump** (the TCK-0108 `status_changed:` precedent): files lacking the line import and take the synthesized backfill below.
- **Import validation — a violation is a conflict, never a silent drop**: timestamps non-decreasing, statuses known, last entry == `status:`. A hand edit of `status:` with no matching history entry appends one at the imported `status_changed:` stamp (else import time) — same rule as TCK-0108.
- **Consistency**: keep `status_changed:` and `closed:` (sort / semantic roles, q-000031), but they must equal the last entry's / last close entry's timestamp; a mismatch is a conflict.
- **Merges**: two branches moving the same ticket already conflict on `status:`; history doesn't worsen that. Union-by-timestamp auto-merge is a possible later improvement, not v1.
- Size is fine (typically < 10 transitions); if it ever isn't, it can move to a sibling mirrored file.

## Backfill for existing tickets

- **Always** (files with no `history:`): synthesize from what we know — creation entry at `created_at`, current status at `status_changed_at`, close at `closed_at` (`source = backfill`, marked approximate for the timeline).
- **Git seed, one-off**: a `scripts/` tool walks `git log --follow` of each `docs/tasks/<ID>-*/ticket.md` (directories move on title change) and reads `status:` / `status_changed:` per commit to rebuild the real sequence, writing it into the frontmatter. After that the mirror carries history, so no CLI command is needed — no CLI-tree / golden change. Commit granularity: transitions between two commits collapse to the committed state (acceptable).

## Relations

- Overlaps TCK-0057 (activity feed's general events table). Kept separate on purpose: narrow, cheap to query, mirrored; the feed can union it later.
- Blocks TCK-0119 (history timeline page).

Done when: every status-change path writes exactly one row and one frontmatter entry (test per path, incl. sync import and bulk move; same-status writes write none); a database rebuilt from the mirror reproduces history exactly; import conflicts on each validation rule; git seed reproduces a scripted fixture repo's transitions (renamed directory included); `just check` (goldens incl. mirror fixtures), embeddings leg, `scripts/e2e-loop.sh` (mirrored), and perf leg (status writes are hot) green; SPEC §5.2 + §5.1 schema + CHANGELOG in the same commit.

## Implementation notes (as built)

- **Storage is a column, not a table**: `tickets.status_history` (schema 11) holds the space-separated `status@at` tokens. History is a ticket field like `status_changed_at` — mirrored, revision-covered, read with the row — so a column keeps row = frontmatter and avoids a per-ticket query on every read. `source` was dropped (nothing needed it).
- **No synthesized backfill rows**: NULL = legacy. A legacy ticket's first move seeds the status it leaves (at its `status_changed_at`); `GET /api/history` answers legacy rows with one synthesized entry and `recorded: false`, and the page draws the time before the first entry as a hatched "unknown" bar.
- **`closed:` consistency rule dropped**: only `status_changed` follows the history's last entry; `closed_at` keeps its TCK-0108 behavior.
- **Mirror**: block list (one item per line), omitted while empty so legacy files stay byte-identical.
- **Git seed**: `scripts/seed-history-from-git.py` (Python 3 stdlib + git; dry run by default, `--write` then `ticket sync`). Pre-TCK-0108 files without `status_changed:` pin to `closed:` else `modified:` (the v8 backfill rule). On a scratch clone of this repo it seeded all 118 tickets and `ticket sync` imported them with 0 conflicts. Importing bumps each ticket's `modified`.
- Tests: `tests/status_history.rs` (every path, legacy seed, mirror both ways, every validation rule, DB rebuilt from the mirror, JSON), `tests/seed_history.rs` (fixture git repo with a rename).
