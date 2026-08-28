## Goal

The board's priority chip (shipped with TCK-0041) names its level on hover and is covered by tests — no restyle, no glyph/bar rebuild.

## Finding

The token-colored priority word chip already exists on the card face (`data-testid="priority-chip"` on TicketCard, `--tk-priority-*` tokens, hidden for `none`) — it landed with TCK-0041, so audit F3's "the card face carries no priority signal" was stale on that point. Residual gaps: the chip carries no tooltip naming the level, and no tests pin it (only the two TCK-0041 board e2e word assertions).

## Fix

- TicketCard: native `title="priority: <level>"` on the priority chip — the house tooltip style (question/blocked badges, ThemeChip); the visible word stays the accessible name, no aria-label, styling unchanged.
- vitest `board.test.ts`: first priority-chip coverage — a board with one urgent row renders the chip (text `urgent`, `title` `priority: urgent`); the all-`none` default fixture renders zero chips.
- e2e `board.spec.ts`: the two TCK-0041 chip assertions extended with the tooltip (BRD-0003 `priority: low`, BRD-0002 `priority: high`); no harness/seed changes.

## Acceptance criteria

- [x] Set priorities show a chip with `title="priority: <level>"`; `none` still renders nothing; styling untouched.
- [x] vitest: urgent chip present with text and tooltip; `none` board has zero chips (2 new tests).
- [x] e2e: BRD-0003 and BRD-0002 chips carry the tooltip attribute.
- [x] `just spa`, `just check`, Playwright board suite all green; no Rust changes; bundle within the 300 KB gzip budget (89.55 KB).
