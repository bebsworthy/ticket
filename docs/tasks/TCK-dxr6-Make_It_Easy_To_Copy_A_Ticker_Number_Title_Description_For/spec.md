## Goal

Copy a ticket's identifying bytes for an agent prompt with one click on
the detail page — no brief, no CLI.

## Ground truth (verified against code)

- `Detail.svelte` renders the ticket id as inert text:
  `<span class="id">{ticketId}</span>` inside `<p class="ident">` (the
  header line above the h1) — the natural click target, and the surface
  the ruling names.
- The detail page already owns a clipboard idiom: `copy-brief`
  (Detail.svelte:776) writes fetched bytes and toasts; the fallback
  contract (toast SHOWS the bytes when the clipboard is unavailable)
  is established by Board's `copyId` (Board.svelte:422).
- The board list rows carry full tickets (`Ticket` in api/types.ts has
  `title`), so the id + title payload needs no fetch.
- `Copy brief` (TCK-gabf) stays the everything-option — it already
  covers the description, so this ticket adds NO second description
  surface.

## Rulings (questions answered 2026-08-29)

- q-000009: the payload is `<ID> — <title>` — one line, id, em dash,
  title (e.g. `BRD-0002 — Smurf herder`).
- q-000010 (free text): **"Make it copyable by clicking the ID on the
  details page"** — the detail page's id line IS the affordance. The
  kebab-menu items, extra sidebar buttons, and palette commands from
  the original draft are DROPPED.

## Design

1. `Detail.svelte`: the `<span class="id">` becomes a real `<button
   type="button" data-testid="copy-id">` styled as the existing id text
   (house a11y: a button, so Enter/space work; tooltip "copy
   `<ID> — <title>`").
2. Click → clipboard gets `<ID> — <title>` → toast `copied <ID> —
   <title>`; clipboard failure falls back to a toast carrying the same
   bytes (the Board copyId contract verbatim).
3. No Rust changes and no other surfaces: the status select beside the
   id keeps its hit target; the brief button keeps its lane.

## Test plan

- Playwright (detail): clicking `copy-id` toasts `copied <ID> — <title>`
  (assert the toast, never a headless clipboard read); the control is
  keyboard-activatable (focus + Enter → same toast).
- SPA unit: the payload line (`<ID> — <title>` — em dash, single line)
  and the fallback path.

## Risks (defaults)

Hit-target proximity: the id sits beside the status select — keep the
button's padding tight so the select's target does not shrink.

## Sizing

S — one button + one toast; SPA-only; 1 commit; one SPEC §7 sentence
(additive UI surface, no wire change).
