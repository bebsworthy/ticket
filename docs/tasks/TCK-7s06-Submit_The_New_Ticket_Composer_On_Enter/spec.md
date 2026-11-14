## Goal

The composer's placeholder promises "Enter to create", but submission rode
only on implicit form submission via the `type=submit` button — a path real
keyboard flows (and automated ones, audit F2) do not reliably trigger. Enter
in the title field must create the ticket.

## Fix

Explicit `onkeydown` on the title input (`NewTicketComposer.svelte`):
Enter → `preventDefault()` (stop the implicit form submission double-fire)
then `submit()`; Escape keeps calling `onCancel()`. IME confirm-Enter is
ignored via `event.isComposing || event.keyCode === 229` (same guard as
RelationsPanel's picker). No behavior change to the submit/cancel buttons,
the busy guard, or error rendering.

## Acceptance criteria

- Unit (`spa/tests/newTicketComposer.test.ts`, jsdom): Enter with a title
  POSTs the trimmed title with `X-Ticket-Project` and calls `onCreated` with
  the returned id; Enter on an empty/whitespace title fetches nothing; two
  Enters before the first POST resolves produce exactly one POST (busy
  guard); a failed POST shows `composer-error` and a second Enter retries;
  Escape cancels without POSTing; IME `isComposing` Enter is inert.
- E2E (`spa/e2e/board.spec.ts`, hermetic spawned server): Enter creates the
  ticket and its card lands in the todo column with exactly one creation
  server-side; Escape closes the composer and creates nothing; Enter on an
  empty title keeps the composer open and creates nothing.
- All existing `data-testid`s unchanged; no Rust, dependency, or dist
  hand-edits (`just spa` rebuilds dist).
