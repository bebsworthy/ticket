## Goal

The web UI answers "what can start now" and "what holds this one", from the one readiness rule (SPEC §4.4, `store/readiness.rs`, TCK-sc5p). It replaces this spec's August definition: inherited blockers count, only **blocking** questions count (q-m2as7pr supersedes q-6v5373w), and so does the assignee unless the lease expired.

## Server (no CLI byte change, no schema change)

1. `GET …/tasks?ready=1` → `ListQuery.ready` → `TicketFilter.ready`: open, live, and `id NOT IN (SELECT ticket FROM (NOT_READY_SQL))`, one clause in `filter_clauses`, so `count_tickets` and the window agree. Composes with every other filter. A closed ticket is never ready: `status=closed&ready=1` is empty.
2. Rows of `GET …/tasks` and the data of `GET …/tasks/{id}` gain `not_ready`: the readiness reasons, a blocker with its `title`, a question with its `text` and `clarify` (handed back to the agent). `[]` for a ready, closed or deleted ticket. Added in the API layer, so `list --json` and `task <ID> --json` stay as they are.
3. Rows of `GET …/history` (API only) and of `GET …/plan` (`tickets`, `unplanned`; API layer, `plan --json` unchanged) gain `ready: bool`: the timeline and the plan load everything once and filter in the browser.

## Web UI

- **Ready** is a shared filter: a toggle in the filter row of all four views, `?ready=1` in the URL, counted, cleared and carried like the others. Board and List ask the server (`ready=1`); Timeline and Plan use the rows' `ready`.
- It filters every column. Open lanes hold their ready tickets in board order; the closed lanes are empty, as with any filter nothing there matches (their rail stays a drop target). The timeline's forecast does not follow it: what is ready now is not what is left to do.
- A ticket created while Ready is on stays visible, or Ready is switched off (a closed lane; a parent that is itself not among the ready rows).
- Card, list row: `⛓ blocked` now comes from `not_ready` (inherited blockers included), title `blocked by <ID> · <title> (via <P>); …`. `waiting on you` for an open blocking question, title the question; `waiting on agent` when every one of them was handed back (clarify).
- Links panel: a strip above the lists of an open ticket that has dependencies or reasons: `Blocked by` + the open blockers (`via <P>`), `Waiting on you`, or `Ready` / `Not blocked`.
- A question event also refreshes the timeline and the plan.

## Docs

SPEC §7 (Ticket views, Kanban, Link management, Timeline, Plan) and §4.4, version bump, CHANGELOG, ARCHITECTURE.

## Tests

Store: `ready` against `not_ready` over the truth table, count and window. API: membership, paging total, composition, closed scope, bad value, annotation shape on list and detail, `ready` on history and plan, and no new key in the CLI's `--json`. SPA unit: URL round trip, wire query, title text, card marks, strip, history and plan filters. e2e: toggle, tooltip, inherited blocker, waiting on you, live flip, carried between views. Perf: the board's list read with and without `ready`.
