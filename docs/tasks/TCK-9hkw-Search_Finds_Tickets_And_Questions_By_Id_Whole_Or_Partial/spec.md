## What is built

A global read-only route, `GET /api/lookup?q=<text>&project=<CODE>`, and the ⌘K palette over it. `ticket search` (CLI) is left alone: a frozen contract. The full contract is SPEC §7 "Lookup by id" and "Command palette" (0.9.66).

## Rules

- Alphabet: `0-9 a-h j k m n p-t v-z` (Crockford, lower-case). A word with `i`, `l`, `o` or `u` is never an id.
- Written out (`<CODE>-…` of a known project, `q-…`): an id anywhere in any text; partial from 2 characters; whole only when more follows (`TCK-k3v9-Title`); a question's URL carries its project.
- Bare (`jvaf`, `ca1cyjb`, `42`): the only word of the text; partial from 3 characters. Beside other words only whole ids, and only in a list of ids. A bare number is the current project's legacy ticket.
- Matches: `exact`, `partial` (written out), `word` (the start of a bare one: may be an ordinary word).
- Order: match, then the text's order, current project, open before closed, tickets before questions. 20 ids, 20 rows, 8 of them not exact.
- Palette: ids (`exact`, `partial`) · commands · text rows · "By id" (`word`). So a word query keeps its rows and their order; only a whole id leads.
- Enter: waits for the rows of the query as typed. A command highlighted with the arrows, or under a query that cannot name an id, runs at once.
- Reading: the inbox's read-only, per-project reader (`server/inbox.rs`, now generic); no write lock, nothing created; unreadable or late (1 s) projects are in `skipped`; only the projects the ids can be in are read.

## Where

`store/lookup.rs` (SQL: primary-key ranges), `lookup.rs` (parsing, matching, order), `server/lookup.rs` (route), `spa/src/api/lookup.ts`, `spa/src/lib/paletteLookup.ts` (which queries ask at all), `CommandPalette.svelte` (one keyed row list in sections). `jumpIdFor` stays the router's.

## Tests

`lookup::tests` (parsing), `server::lookup` (the description's table over HTTP, limits, unreadable and busy projects), `api::errors`, `guard`, vitest (`paletteLookup`, `routes`, `allQuestions`), `e2e/palette.spec.ts`.
