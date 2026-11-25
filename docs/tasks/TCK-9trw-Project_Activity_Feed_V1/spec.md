# Proposal

Replaces the plan of August (a table of events written by every store method). Since then the project records most of what that table would hold, so this reads instead of writing. Decided: read what is recorded (q-4ekkabk); no dot on cards (q-trtt2kk).

## What changed since the ticket was filed

| Wanted | Now |
|---|---|
| "What happened while I was away" | `ticket changes` and "Since your last visit" (TCK-sscm) |
| Status moves with actor and reason | `status_history` (TCK-1s8b), reason notes (TCK-s19b) |
| Comments, questions, answers, with actor | `discussion_events`, committed as `discussion.jsonl` |
| Assets | `asset_events`, committed as `assets.jsonl` |
| Comments on documents | `_docs/comments.jsonl` |
| Who | actors on all of these |

In this project, 2026-11-25: 700 status entries (455 with an actor), 302 discussion events (209 with one), 43 asset events. Not recorded anywhere: edits of title, description, spec and report; links; theme, release and assignee changes; board order.

What is left of the ticket is one thing: a chronological list of who did what, to scroll and filter, with no starting point needed.

## 1. The core: `src/activity.rs`

`activity_with(resolved, &ActivityQuery) -> Output`. One entry per recorded fact, newest first:

`{at, kind, ticket, title, actor?, entity?, text?, from?, to?, note?}`

| `kind` | From |
|---|---|
| `created` | the ticket's `created_at`; actor of its first status entry |
| `moved` | a status entry: `from`, `to`, the reason note |
| `comment`, `comment-closed` | `comment.add`, `comment.close`; `text` is a one-line preview |
| `question`, `answered`, `resolved` | `question.add`; `question.answer` and `question.approve`; `question.resolve` |
| `asset` | `asset.add`, `asset.replace` |
| `doc-comment` | the document comment log; `ticket` absent, `entity` the path |

- Reads only. No table, no migration, no mirror change. The past is there on the first day, and every clone shows the same.
- Entries made in one write (several assets, approvals of one question) are one entry each; the view groups them.
- A first status entry is not a move of its own: it is the `created` entry.
- Deleted tickets: their entries stay, marked `deleted`. Purged ones are gone.
- Order: `(at, ticket, kind, entity)`, all descending, so that pages never repeat or skip.
- Cursor: that tuple, opaque. A page is 100 entries, at most 500.

## 2. Surfaces

- `GET /api/projects/{CODE}/activity?ticket=&kind=&actor=&cursor=&limit=`. An unknown parameter is 422, as elsewhere. It is refetched on the events that invalidate `/api/changes`.
- **Page** `/:code/activity`, in the sidebar's Project group. Rows grouped by day: time, actor, one sentence, the ticket (a ticket link as everywhere). Filters: kind, "only agents / only me", the theme filter of the views does not apply. "Show more" at the end.
- **CLI**: none in this ticket. `ticket changes --since <date>` answers the agent's question; a per-ticket `activity` is TCK-tawn, on the same core (`ticket=`).

## 3. Documents

SPEC §7 (Activity, the route), its version; ARCHITECTURE; CHANGELOG. No CLI, golden, storage or mirror change.

## 4. Tests

- Engine: each kind gives exactly its entries; the order is total; walking pages of 1 gives what one page gives; filters; deleted and purged; a ticket without recorded history (before TCK-0118); clock ties.
- Server: pagination, 422, parity with the core, project scope.
- SPA: rows, grouping by day across the time zone, filters, live refresh; e2e: create, move with a reason, comment, answer: four rows, newest first.
- Perf: a budget for the first page at 10,000 tickets (the fixture has the history).

## Risks

- Building the list reads all logs. Estimated small (about 1,050 rows here) and bounded by SQL on `at` for the discussion and asset tables; status histories are JSON in a column and must all be decoded. The perf test decides whether a narrower query is needed.
- Actors are missing on older rows. The sentence then has no subject ("moved to done").

## Size

M: one core, one route, one page.

## Out of scope

Recording edits, a dot on cards, agent run events, notifications, per-ticket activity (TCK-tawn), the status brief (TCK-2h35).
