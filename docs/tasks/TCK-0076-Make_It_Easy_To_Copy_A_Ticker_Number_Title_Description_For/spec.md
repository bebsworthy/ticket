## Goal

Copy a ticket's identifying bytes (id, id + title, description) straight
from the UI so an agent prompt can be seeded without opening the brief
or touching the CLI.

## Ground truth (verified against code)

- `CardMenu.svelte` is a two-page bits-ui DropdownMenu (root / move-to);
  the root page already carries Open, **Copy ID**
  (`data-testid="card-menu-copy"`, `onCopyId`) and Move to… — new copy
  entries slot beside Copy ID on the same page.
- `Board.svelte:422` `copyId` owns the clipboard + toast contract
  (fallback: the toast SHOWS the bytes when the clipboard is
  unavailable) — new copy actions ride the same owner.
- The board list rows are FULL tickets (`Ticket` in `api/types.ts`
  carries `title` AND `description`) — copying a card's description
  needs no extra fetch.
- `Detail.svelte:776` (`data-testid="copy-brief"`) already copies the
  whole agent briefing verbatim (TCK-0064's `/brief` core). This ticket
  adds LIGHTER copies; the brief stays the everything-option.

## Design (recommended)

1. CardMenu root gains two items beside Copy ID:
   - **Copy id + title** — clipboard gets `<ID> — <title>`, one line,
     paste-ready as an agent prompt header.
   - **Copy description** — the description markdown verbatim (the
     stored canonical bytes; an empty description copies empty and
     toasts "no description").
2. Board gains the clipboard owner functions (`copyId` stays;
   `copyTitleLine` / `copyDescription` follow the same toast contract:
   "copied …" / fallback toast with the bytes).
3. Detail sidebar: the same two entries as buttons beside Copy brief
   (ticket + description are already in memory there; testids
   `copy-id-title`, `copy-description`).
4. No Rust changes: no new API — the list/detail payloads already carry
   the bytes, and the brief endpoint stays the heavy option.

## Test plan

- Playwright board.spec: the kebab shows the new items; headless CI
  clipboard reads are permission-gated, so assertions ride the toast
  contract (same idiom as Copy ID today).
- Detail: the buttons render beside Copy brief and toast on click.
- SPA unit (vitest): payload shapes (`<ID> — <title>`; description
  verbatim; the empty-description path).

## Risks (defaults)

Menu growth: the root page goes 3 → 5 items — still one page, no
submenus. Headless clipboard flake: never assert on a clipboard read,
only on the toast.

## Sizing

S — one menu, two buttons, shared toasts; SPA-only; 1 commit; one SPEC
§7 sentence (additive UI surface, no wire change).

## Open questions

Q1 (filed): the id+title payload shape — `<ID> — <title>` (recommended)
vs `<ID> <title>` vs title only.
Q2 (filed): scope — card kebab + detail buttons (recommended), or also
a command-palette entry (the TCK-0055 channel)?
