## As built
- `Store::open_ticket_count()`: live tickets that are not done or canceled.
- `GET /api/projects` and `ticket project list --json` rows gain `open_tickets` beside `tickets` (both `null` when the database cannot be opened). Additive; the CLI's markdown table and `project show` keep the total.
- The switcher shows `TCK · <open>`, the picker `<open> open`, and its note `Serving TCK · <open> open`.
- **Live:** a status move now changes the count, and its event only says `updated`, so every task event refetches `/api/projects` (before: only created, deleted, restored). That request opens each registered database, 10 to 20 ms for the 7 registered here, process start included; a burst of events shares it (`SharedRefetch` in `feed.svelte.ts`: one in flight, one behind it). As before, other projects' counts refresh only with that request.

SPEC 0.9.41 (§7).
