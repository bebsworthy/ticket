---
id: TCK-50ds
was: TCK-0075

title: 'Flaky board e2e — keyboard menu move (TCK-c889/0069): Enter falls through to the card and routes to detail under load'

status: canceled
closed: 2026-11-14T19:18:07Z
status_changed: 2026-11-14T19:18:07Z

theme:

release:

created: 2026-08-29T08:38:16Z

blocks: []

related: []

parent:

rank:
---

# Description

Surfaced during the TCK-n0y7 verification pass (2026-08-29): the board
e2e test "keyboard menu move (no pointer)" (`spa/e2e/board.spec.ts:285`)
fails intermittently under machine load — measured 3/6 and 2/10 runs on
BOTH the pre- and post-TCK-0073 trees (the TCK-n0y7 fix is unrelated;
serial mode just stops the suite here first).

**Failure signatures (both observed):**

1. `card-menu-back` never receives focus after the Move-to flip
   (`expect(card-menu-back).toBeFocused()` times out).
2. The Enter keystroke falls through to the CARD and navigates to the
   detail route — the failure snapshot shows `/BRD/t/BRD-0001` (detail:
   "Kanban foundation" heading + status combobox) while the test keeps
   waiting on board locators, so
   `expect([data-status="backlog"] [data-id="BRD-0001"])` times out.

**Reading:** a race between the test's keystrokes and the bits-ui
DropdownMenu's portal mount/flip (TCK-3fbb migrated the menu to bits-ui).
`menu.focus(); menu.press("Enter")` and the later `move.press("Enter")`
can land while the menu content is not yet interactable; the keystroke
then reaches the card (or nothing), and the card's activation routes to
detail. `await expect(move).toBeVisible()` already guards the second
press but "visible" is evidently not "ready to take focus/keys" here.

**Sizing:** S — likely one of: wait on the menu container's
`data-state`/focused trigger before keystrokes, or assert-and-retry the
flip. Product-side focus handling should be inspected too (does the
trigger reliably own Enter on first press?).

**Do not chase:** SSE/fixture state — the CLI fixture and server state
are identical in pass/fail runs; it is a pure UI-keyboard race.


## Closed 2026-11-14 — no longer reproducible
188 runs passed under CPU load on the current tree; the user chose to close it. Reopen if the flake returns.
