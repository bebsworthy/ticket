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
- The detail page already patches metadata (the priority select rides
  `taskUpdate`) and the desc/spec editors carry the TCK-0025
  external-change etiquette (dirty / stale marks). A title edit rides
  the same patch path: the SSE `task` event refetches the board lists
  and every card re-renders the new title live.

## Design (recommended: rename on the detail page)

1. The detail h1 becomes an edit affordance: click the title (or a
   small pencil button beside it) swaps the heading for a single-line
   input (`data-testid="title-edit"`, prefilled). Enter saves, Escape
   cancels, blur saves — the composer's keyboard contract (TCK-0049
   precedent).
2. Save = `taskUpdate(id, {"title": …})` through the existing meta
   patch path: success toasts `renamed <ID>`; a validation error
   (empty / multi-line) toasts the server's message and keeps the
   editor open.
3. Board cards are NOT inline-editable — selection, DnD and the
   keyboard triage layer own that surface; they re-render the new title
   via the SSE refetch. CLI/agent flows unchanged.
4. No Rust changes: the PATCH, validation, mirror, and SSE are already
   wired.

## Test plan

- Playwright: rename on detail → the board card shows the new title
  within the SSE budget; reload persists; empty title → error toast,
  editor stays open; Escape cancels with zero writes (API probe).
- SPA unit: the Enter/Escape/blur contract; a rename landing while a
  desc editor is open keeps the dirty/stale marks honest (title rides
  metadata — desc/spec hashes reproduce themselves, TCK-0005).

## Risks (defaults)

Interaction conflicts around the h1 (the ticket id line and Copy brief
live nearby) — keep the hit target tight and keyboard-reachable.

## Sizing

S — one edit affordance + toasts; SPA-only; 1 commit; one SPEC §7
sentence.

## Open questions

Q1 (filed): detail-page only (recommended), or also inline rename on
board cards?
Q2 (filed): interaction — click the title to edit (recommended), an
explicit pencil button, or a kebab-style Rename entry?
