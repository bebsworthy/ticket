# Spec — Task priority

## Goal

One coarse priority axis on every ticket, expressible in CLI, mirror,
API, and SPA — the same vertical shape as the existing status / theme /
release fields. No new machinery: a column, a frontmatter line, a JSON
field, a chip.

## Vocabulary (pending Q1)

`urgent | high | medium | low | none`, default `none`, enforced by a
CHECK constraint like `status`. Words rather than P0–P3: mirrors are
read by humans and words read better in frontmatter diffs. Sort order is
urgent first, `none` last (ties fall back to `num`).

## Phase 1 — store + CLI + mirror

- Append-only migration (schema version bump):
  `ALTER TABLE tickets ADD COLUMN priority TEXT NOT NULL DEFAULT 'none'`
  plus CHECK — follows schema.rs's append-only rule.
- `ticket task new --priority <level>`.
- `ticket task <ID> priority <level|none>` — dedicated command,
  symmetric with `move` (shape pending Q3); also accepted by
  `update` JSON.
- `ticket list`: `--priority <level>` filter and `--sort priority`.
- Mirror: `priority:` line in ticket.md frontmatter; an absent line on
  old files imports as `none` (never a sync conflict); sync round-trip
  covered by tests.

## Phase 2 — API + SPA

- Ticket JSON carries `priority`; PATCH validates like status (422 on
  unknown level).
- Board: column sort becomes (priority, num) with a created↔priority
  toggle persisted in localStorage (like the closed-group toggle) —
  default pending Q2. Cards show a color-coded priority chip; `none`
  renders nothing.
- Detail: priority selector beside the status control.
- SSE: nothing new — task-row changes already refetch.

## Phase 3 — tests + gates

- Rust: migration over an existing DB, CHECK rejection, mirror
  round-trip (present / absent line), list filter + sort.
- SPA: boardModel sort unit tests; e2e on the hermetic fixture — set
  priorities via CLI, assert column order, chip render, and a detail
  PATCH round-trip.

## Acceptance

- `ticket task <ID> priority high` round-trips through the mirror and
  survives `ticket sync` + reopen.
- Board columns order by priority when the toggle says so; `none`
  sorts last, ties by `num`.
- Old projects migrate in place; an absent frontmatter `priority:` line
  is not a sync conflict.
- All gates green: cargo test, clippy, tsc, vitest, e2e.

## Non-goals

- Manual reorder / rank inside columns (possible follow-up: fractional
  rank drag-to-reorder).
- Cross-project priority views.


## Build journal (post-answers)

All three questions approved as suggested: words (`urgent|high|medium|low`,
default `none`), board toggle defaulting to priority, dedicated
`priority <level>` subcommand.

Landed exactly as specced, plus three decisions the implementation forced:

1. **Priority is hashed into `revision`** (meta slot between `release` and
   `closed_at`). Not specced upfront, but the sync engine's
   both-sides-changed detection compares recorded revisions — an
   importable frontmatter field outside the hash would let a concurrent
   DB-side priority change be silently clobbered by an auto-import.
   Stored revisions change once per ticket, on next write (self-heal;
   goldens re-pinned, MD_FMT_VERSION stays 1 — values-only churn).
2. **The v2 FTS backfill got a stable projection** (`doc_in_tx`: id, title,
   description, spec, deleted_at). The whole-row SELECT it used broke the
   moment v4 added a column: migration post-hooks run against older
   schema levels, so whole-row reads there are a standing trap. The
   projection is now the invariant, documented in fts.rs.
3. **The list table is unchanged** (frozen contract): `--sort priority`
   orders urgent-first/none-last/num-ties in SQL (composes with LIMIT);
   `--json` carries the field; `task <ID>` shows `priority: <word>` only
   when set.

Gates: 701 Rust tests (11 new in tests/priority.rs), clippy clean,
207 SPA units (4 new sort tests), 43 e2e (2 new: board ordering + toggle
persist; detail PATCH + chip), tsc clean, zero-warning build,
bundle 88.5 KB gzip / 300 KB budget. Dogfood `ticket sync`: 45 clean,
0 conflicts after in-place v4 migration.
