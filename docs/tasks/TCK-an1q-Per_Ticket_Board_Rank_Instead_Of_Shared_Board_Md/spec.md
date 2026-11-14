## Goal

Every board drag rewrites the one shared `<task_dir>/_board.md` (`mirror/board.rs`), so nearly
every merge conflicts there, and its pure-projection policy (`resolve_board_drift`) silently
drops one side's order. Carry each ticket's `card_rank` in its own `ticket.md` as a `rank:`
line and retire `_board.md`; order then conflicts only when both sides move the same card.
This reverses q-000017 ("a dedicated ordering file, not per-ticket frontmatter", TCK-4ra7);
the SPEC §4.1 `card_rank` row and the `board.rs` docs must say so.

## Design

**The line.**
- `rank: <integer>`: the numeric value of the fixed-width key (`rank::parse`), so key
  `000000131072` is written `rank: 131072`. The padded string would need quotes
  (`yaml_scalar` quotes number-like values; `0755`-style zeros read as octal), and an integer
  is easy to hand-edit. Bare `rank:` when `card_rank` is NULL (closed tickets, q-000019, or a
  malformed DB key).
- Placed in its own blank-line-separated group after `parent:` (TCK-1qtv layout), so a
  rank change never shares a hunk with another field. Order after TCK-1qtv/0130: `id, was,
  title, status, closed, status_changed, theme, release, created, blocks, related, parent,
  rank[, assignee][, deleted]`. Rendered in `render_ticket_md_with_parent`.
- **Not revision-covered**, as before (`hashes.rs` docs). Every rank write already
  regenerates the mirror in the same command, so `mirror_state` stays current. A DB-side
  rank written in a crash window can be overwritten by a file rank: last-write-wins on order
  only, the same as `_board.md` today.

**Import** (`apply_ticket_md`). `RawFrontmatter.rank: Option<i64>` (missing or bare → `None`).
- Valid values are `0 < v < 10^RANK_WIDTH`; anything else is a conflict naming the line,
  checked before any field applies.
- It is an edit only when `key(v)` differs from the DB's `card_rank`. Missing or bare is
  never an edit; regeneration re-adds it.
- With a status change in the same file (a pulled move), the file's rank wins and the card
  keeps its moved-to place, as with `status_changed`. A status edit whose rank still equals
  the old key appends to the bottom, as today. In a closed status the rank is ignored.
- **Conflict-marked rank (no merge driver).** Before parsing, `ticket.md` bytes go through
  `resolve_rank_markers`: when every conflict-marker hunk in the file contains only `rank:`
  lines (one per side, plus an optional diff3 base section), the hunk is replaced by the
  lower valid key and parsing continues; the file is regenerated clean after the import.
  Any other marker hunk leaves the file unparseable: a conflict, as for any marked file
  (TCK-9rzk). This is how the "lower key wins" decision holds without the driver.
- Applied via a new `Store::set_card_rank_imported(id, Option<&str>)`: bumps `modified_at`
  (monotonic), never the revision, like `apply_board_order`. `rank` joins the import note's
  `fields`.

**Adoption** (`adopt_dir`). `AdoptTicket` gains `card_rank`; a valid file rank wins.
Otherwise the row is seeded at the column tail (`rank::between(tail, None)`), replacing
`rank::initial(num)`, because TCK-17w7 retires `num`.

**Equal ranks after a merge.** Two clones that append to the same column both compute
`tail + RANK_STEP`.
- Ties are legal. Reads order by `(card_rank, <TCK-17w7 tie-break: created_at>, id)` in
  `column_order`, `board_sections` and the list SQL (`store/tickets.rs`, `card_rank, num`
  today). Order is deterministic on every clone with no write.
- Healing is lazy. An insert between equal keys makes `rank::between` return `RankExhausted`
  (`mid <= lo`), and `rank_for_position` re-spaces.
- Re-spacing must now report the re-keyed ids so their files regenerate (`respace_column`
  updates rows silently today). Keep it narrow: re-key only the colliding run plus the gap it
  needs. `order set` (`apply_board_order`, which re-spaces the whole column) assigns
  `between()` keys above the first unlisted card, and re-spaces only on exhaustion.

**`_board.md`: dropped, not kept as a view.** Any committed aggregate of every ticket
conflicts on concurrent drags, read-only or not. The board lives in the SPA, `ticket list` and
`ticket order <status>`. A one-time retirement in the mutating pass replaces
`board::board_pass`:
- File clean (it matches its recorded row or the canonical render) → delete the file and its
  `mirror_state` row; the user commits the deletion.
- Drifted or unparseable → leave the file and drop its row, with one stderr warning:
  `_board.md is no longer read (order lives in each ticket.md rank:) — its unimported edits
  were not applied; delete it`.
- CHANGELOG precondition: run `ticket sync` with the old binary first. TCK-17w7's migration
  already requires a clean tree.

## Files & functions to change

- `crates/ticket/src/mirror/mod.rs`: `render_ticket_md_with_parent` (the `rank:` line); remove
  the `board::board_pass` calls in `import_pass` and the `resolve_board_drift` calls in
  `regenerate_ticket_impl` and `purge_ticket`; the `pub use board::…` exports; docs.
- `crates/ticket/src/mirror/board.rs`: reduce to the retirement helper, or delete it and move
  the helper into `mirror/mod.rs`.
- `crates/ticket/src/mirror/import.rs`: `RawFrontmatter`, `ParsedTicketMd`,
  `apply_ticket_md`, `adopt_dir`, docs.
- `crates/ticket/src/store/tickets.rs`: `set_card_rank_imported`, `AdoptTicket.card_rank`,
  tie-break SQL; `respace_column` and `apply_board_order` return re-keyed ids and re-space
  narrowly. `store/rank.rs`: a run-local re-space helper; `initial` retired.
- `crates/ticket/src/task/order.rs`: `order_set_with` drops `board_pass` and regenerates
  every re-keyed id. `task/mod.rs`: move and update paths regenerate re-spaced neighbours.
- `crates/ticket/src/sync/mod.rs`: remove `Audit.board`, `preview_drift`, `classify_board`,
  the board arm of `run_repair` and the `"board"` key in `build_report`; add the retirement
  step. `sync/resolve.rs`: remove the `board_rel_path` special cases (about lines 276, 410
  and 553).
- `docs/SPEC.md` §4.1 `card_rank`, §5.2 tree/layout/`_board.md` paragraph, §6 `order set`
  ("the `_board.md` hand-edit rule", "the board file regenerate"), §7 Kanban ("external
  `_board.md` import"), Changelog; `CHANGELOG.md`; `docs/ARCHITECTURE.md` §4;
  `scripts/e2e-loop.sh` (the golden tree loses `docs/tasks/_board.md`).

## Migration of existing files

No schema change (`card_rank` exists since v5). TCK-1qtv's catch-up flag also fires on a
clean `ticket.md` without a `rank:` key (open tickets get a number, closed ones a bare line).
The mutating `ticket sync` regenerates those files and then retires `_board.md`. Per repo:
`ticket sync`, then commit the rank lines and the deletion.

## Contract changes

Mirror layout: one new line, one file removed. `ticket sync --json` loses its `board` object.
SPEC §6 `order set` wording changes. No CLI render change (`list`'s `#` column is unchanged),
so no golden moves and `MD_FMT_VERSION` stays.

## Test plan

- Retirement tests replace the `mirror/board.rs` units: clean → deleted; drifted → kept,
  warned.
- `resolve_rank_markers` units: a rank-only hunk (2-way and diff3) takes the lower key; a
  hunk mixing rank and another line stays a conflict; an invalid key on one side takes the
  valid one.
- `tests/mirror.rs`: the byte-exact example re-pinned (open: number; closed: bare).
- `tests/import.rs`: a rank-only edit reorders, bumps `modified_at` and leaves the revision;
  out of range or a non-integer conflicts with the file preserved; status plus rank keeps the
  file's rank; status alone appends; a rank on a closed status is ignored.
- Adoption keeps the file rank; equal adopted ranks order by the TCK-17w7 tie-break.
- `tests/board_order_cli.rs`: `order set`, `move --top/--bottom` and `next` output are
  unchanged; `order set` changes only re-keyed tickets' files (assert the changed-file set);
  an insert between equal keys re-spaces narrowly and leaves every re-keyed file clean.
- `tests/fresh_db.rs`: column order restored from `rank:` lines alone.
- Git probe (hermetic): A drags X while B drags Y in one column → clean merge, and
  `ticket sync` imports both ranks with exit 0. Both append to the same tail → equal ranks,
  deterministic order, and a later drag between them heals.
- `tests/sse.rs`: a rank-only import still emits the board-order gap.
- Gates: `just check`, embeddings leg, `scripts/e2e-loop.sh`, Playwright (board drag), and
  the perf leg (the `list`/`order` SQL changes).

## Step order

1. Tie-break SQL, narrow re-spacing and re-keyed-id reporting (no format change). 2. Render,
parse, import and adopt `rank:`. 3. Retire `_board.md` (sync, resolve, order, mirror call
sites) and add the catch-up flag. 4. SPEC, CHANGELOG, ARCHITECTURE, e2e-loop; commit.

## Risks

- A re-space touches several files; re-spaces on both sides of a merge conflict across that
  run.
- Drags now dirty a `ticket.md` (noisier `git log`). External readers of the sync JSON
  `board` key break (none in-repo). SSE is unaffected: `scan_board_print` reads DB ranks.

## Resolved questions (2026-11-13)

Decided by the owner; where the text above says otherwise, these win.

- **Both sides re-rank one card:** not a conflict. The lower `rank:` key wins deterministically (TCK-9rzk driver and import both apply it); order data is never worth a human decision. Without the driver, plain git conflicts on the `rank:` line and import of a conflict-marked rank line takes the lower key too.

## Layout note (2026-11-13)

`rank:` is its own blank-line-separated group in `ticket.md` (TCK-1qtv layout decision), after `parent:`, so a rank change never shares a hunk with any other field.
