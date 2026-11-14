## Goal

Edit a ticket's title in the web UI — today the SPA renders the title
read-only and renaming requires the CLI.

## Ground truth (verified against code)

- `Detail.svelte:661` renders `<h1 data-testid="detail-title">{ticket.title}</h1>`
  — static text, no affordance.
- The wire path exists: `PATCH /api/tasks/{id}` accepts `title`
  (`update_ticket_tx`, store/tickets.rs:814). `validate_title` enforces
  a non-blank single line (no CR/LF); a no-op patch writes nothing; a
  real write bumps `modified_at` + revision and regenerates the mirror —
  identical semantics to the CLI (SPEC §4/§5).
- The detail page already patches metadata via `patchMeta` (the status
  select and sidebar theme/release ride it) and the desc/spec editors
  carry the TCK-g1d6 external-change etiquette (dirty / stale marks). A
  title edit rides the same path: the SSE `task` event refetches the
  board lists and every card re-renders the new title live.

## Rulings (questions answered 2026-08-29)

- q-000011: **detail page only** — board cards re-render via SSE; no
  inline card editing (selection/DnD/keyboard own that surface).
- q-000012: **click the title to edit, with a small pencil button as
  the visible affordance.**

## Design

1. The detail h1 gains a small pencil button beside it
   (`data-testid="title-edit"`) and clicking the title text also opens
   the editor: the heading swaps for a single-line input (prefilled,
   `data-testid="title-input"`). Enter saves, Escape cancels, blur
   saves — the composer's keyboard contract (TCK-7s06 precedent).
2. Save = `patchMeta("title", value)` through the existing meta patch
   path: success toasts `renamed <ID>`; a validation error (empty /
   multi-line) toasts the server's message and keeps the editor open.
3. Board cards re-render the new title via the SSE refetch. CLI/agent
   flows unchanged.
4. No Rust changes: the PATCH, validation, mirror, and SSE are already
   wired.

## Test plan

- Playwright: rename on detail → the board card shows the new title
  within the SSE budget; reload persists; empty title → error toast,
  editor stays open; Escape cancels with zero writes (API probe).
- SPA unit: the Enter/Escape/blur contract; a rename landing while a
  desc editor is open keeps the dirty/stale marks honest (title rides
  metadata — desc/spec hashes reproduce themselves, TCK-s7y9).

## Risks (defaults)

Interaction conflicts around the h1 (the id line and header controls
live nearby) — keep the pencil's hit target tight and the whole
affordance keyboard-reachable.

## Sizing

S — one edit affordance + toasts; SPA-only; 1 commit; one SPEC §7
sentence.
