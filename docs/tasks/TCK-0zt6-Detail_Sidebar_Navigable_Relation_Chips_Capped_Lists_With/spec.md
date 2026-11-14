## Problem

A UX review of the detail sidebar (2026-08-31) flagged the relations panel:

1. **Unbounded lists.** Every linked id renders as a chip, forever — a ticket
   with 17 `related` links pushes `similar` and the sync disclosure off-screen,
   and on phones (TCK-649q stacks the sidebar FIRST) the wall of chips sits
   between the reader and the ticket body.
2. **Chips are a navigation dead-end.** The chip is a `<span>` — not clickable,
   full title reachable only via a hover-only `title` tooltip. The adjacent
   `similar` rows ARE buttons that navigate; two link lists with opposite click
   behavior trains the wrong reflex either way.
3. **The remove `×` is a mis-tap hazard.** Tiny hit target (~16px tall), the
   accessible name is literally "×", no undo — one fat finger on touch
   silently deletes the link.
4. **`+ add` does not reflect state** — it toggles the picker closed but the
   label never changes and `aria-expanded` is absent.

## Plan (all in `RelationsPanel.svelte` unless noted)

- Cap each list at **5** visible chips; when a list holds more, render a
  `show all N` / `show less` toggle (`data-testid="relations-toggle"`)
  under the chips. The h4 count keeps reporting the full length. Default
  collapsed on every mount (the shell remounts per navigation).
- Chips become real `<button>`s (same `data-testid="relations-chip"` skin)
  that navigate palette-style via `router.go` — new optional `code` prop
  (Detail passes the project code; unit-test mounts omit it and chips
  render inert). Title tooltip stays. Keep the chip's id-up-front text.
- Status dot on chips via `lib/statusColor` + the resolved ticket's status
  (appears when the lazy `known[]` resolution lands) — scan value: spotting
  closed items in a long related list.
- Remove button: `aria-label="remove link <id>"`, hit target grown to a
  ~24px square, visual `×` unchanged.
- `+ add` gains `aria-expanded` and flips its label to `close` while the
  picker is open (testid unchanged).

## Acceptance

- A list with >5 chips shows 5 + the toggle; toggling reveals the rest and
  back; counts in the h4 unaffected.
- Clicking a chip navigates to the target ticket (Detail-mounted; e2e).
- Remove buttons carry per-id accessible names; hit target >= 24px.
- Unit tests (relations.test.ts) for cap/toggle/navigation-inert-without-code/
  aria-labels; e2e editor.spec.ts picker flows still green.

## Gates

`just check`, Playwright e2e, rebuilt `spa/dist` in the same commit. SPEC §7
link-management bullet + SPEC changelog entry + product CHANGELOG line.
