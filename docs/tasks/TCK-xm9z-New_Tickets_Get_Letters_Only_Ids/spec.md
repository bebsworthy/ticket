Decision: ADR 0005 (option 2, §3.2). Generator only; nothing migrates.

## What is built

- `ids::LETTERS`: the 22 letters of the id alphabet (`abcdefghjkmnpqrstvwxyz`). `ids::draw_letters(bits, len)` makes a suffix of them from a 64-bit draw; a longer suffix of the same draw starts with the shorter one.
- `draw_ticket_id` (so `task new`, its API, and the `next_free_id` of a duplicate-id report) draws with it. Redraws stay as they are (row, alias, directory; one letter more every 8 rejects; Conflict after 32). The all-digit rejection goes: it cannot happen.
- `suffix_len(n, alphabet)`: the smallest L ≥ 4 with `n² / (2·alphabet^L) ≤ ID_BIRTHDAY_BUDGET`. `n` is unchanged: ticket rows, tombstones included, + 1.

| Alphabet | 4 up to | 5 up to | 6 up to | 7 up to |
|---|---|---|---|---|
| 22 (tickets) | 342 | 1,605 | 7,529 | 35,315 |
| 32 (`c-`, `q-`, `a-`; minimum 7) | 724 | 4,096 | 23,170 | 131,072 |

## What does not change

Comment, question and asset ids (`c-`, `q-`, `a-`): alphabet, generator and lengths. Every parser and id shape, the CLI tree and help, the markdown format (only seeded ids in goldens move), storage schema, existing ids and aliases. No word filter.

## Tests

- Thresholds for both alphabets; `discussion::id_len` keeps 32; the 343rd ticket draws five letters in the store.
- Draws: only the 22 letters, all of them at each place, 4 to 24 long, prefix-stable.
- A drawn suffix at each length passes every id and directory parser and is no legacy, `c-`, `q-` or `a-` id.
- `lookup`, the text chips, the router, `paletteJump` and the `ticket-links` mod take a four- and a five-letter id, and leave a plain word alone.
- `scripts/e2e-loop.sh` checks that a new id is letters only.

SPEC §4.1, §4.2 and §10 with a version bump, CHANGELOG, ARCHITECTURE, README, ADR status line.
