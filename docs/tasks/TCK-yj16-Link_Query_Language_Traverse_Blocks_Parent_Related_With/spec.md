# Proposal

A short query language of `key:value` terms, as GitHub and Linear have it, with a few keys that follow links. It replaces the PPMQL subset of the first draft (q-btxmcfp: "recommend a better simpler query language"). Decided: this language (q-3jzhnc5); command, API and the web filter row (q-a423yeh). `has:spec` uses the skeleton rule of TCK-e97g: a spec nobody has written is none.

## 1. The language

```
query = term*            every term must hold
term  = ["-"] ( word | "quoted words" | key:value[,value…] )
```

- No keywords, no brackets, no operators. **Space is AND, comma is OR, a leading `-` is NOT.**
- A term without a key is text, as in the find field today: every word must be found.
- A value with a space is quoted: `assignee:"Boyd E"`. `\"` inside quotes.
- Keys and status names in any case. An id may be the start of one (TCK-rzaz).

| Key | Keeps tickets | Values |
|---|---|---|
| `status:` | in a status | a status; `open`, `closed` |
| `theme:` `release:` `assignee:` | with that value | a value; `none` |
| `is:` | | `ready`, `blocked`, `open`, `closed`, `assigned` |
| `has:` | | `spec`, `report`, `questions` (open ones), `comments` (open ones), `assets`, `children`, `parent`, `blockers` (open ones) |
| `created:` `modified:` `closed:` `moved:` | at that time (`moved` is the last status change) | `7d` = in the last 7 days (`h d w`); `>7d` = longer ago; `2026-11-01` that day; `2026-11-01..2026-11-15`, either end open |
| `under:` | below that ticket, at any depth | an id |
| `child-of:` | directly below it | an id |
| `blocks:` | that block it, directly or through others | an id |
| `blocked-by:` | that wait for it, directly or through others | an id |
| `related:` | related to it, directly | an id |
| `id:` | that ticket | an id |

The three questions of the ticket:

```
under:TCK-k59a                        with --tree: as a tree
blocks:TCK-9trw is:open               what still blocks it
is:ready status:todo modified:7d
```

And: `-has:spec status:todo`, `theme:web-ui,cli has:blockers`, `is:open assignee:none moved:>30d`.

What it cannot say: OR between different keys, "has a neighbour such that …" beyond `has:` and `is:blocked`, a traversal from a set of tickets, paths other than the tree. Nothing in the three questions needs them, and each can be a key later without changing a query written before.

Scope: every live ticket, open and closed; deleted ones never. No hidden default.

## 2. Command

`ticket query <QUERY> [--tree] [--limit N] [--json]`; `-` reads the query from stdin. A read: no import, no lock.

- The table of `ticket list`, same columns, board order.
- `--tree`: the matches nested under each other by parent. A match whose parent is not a match, but has a matching ancestor, hangs under that ancestor; the rest are roots. For `under:X`, X is the root line.
- `--json`: `{query, rows, total, shown}`; with `--tree` the rows carry `depth` and `parent`.
- Nothing found: exit 0, and one line naming the first term that left nothing (`nothing left after status:todo (4 before)`).
- A bad query: exit 1 with the position, the line and a caret under it. Unknown keys and values list the known ones; an unknown ticket id is an error, as elsewhere.

`ticket list` and `ticket search` stay as they are.

## 3. Execution

- `src/query/`: parser (typed terms with spans) and evaluation, no SQL. `store/query.rs`: live tickets with the facts (readiness from `store/readiness.rs`, not a copy) and all edges in one snapshot; text terms through the FTS helper.
- Link keys walk in memory, each ticket once, so cycles end.
- A query is at most 1 KiB. Budget 150 ms at 10,000 tickets (perf test).

## 4. API and web UI

- `GET /api/projects/{CODE}/query?q=&limit=`: the core. A bad query is 422 with `{position, expected}`.
- The find field of the filter row understands the same terms, with no prefix: plain words filter as today, and as soon as a term has a known `key:` the server evaluates the query. The board, list and timeline then show the ids it returned, inside their usual scope; the query is in the URL as the find text is today. Theme, release and Ready chips still apply on top.
- A word with a colon whose key is unknown is text while typing (`http://…`, `TODO:`) in the web; the CLI and the API refuse it, since a misspelt key must not quietly match nothing. Quoting makes it text everywhere.
- An error (a bad value, an unknown id) shows as one line under the field, and the last good result stays.
- A small "?" in the field opens the table of keys. Refreshed on the events that refresh the list.

## 5. Documents

SPEC §6 ("Query") and §7, version; `MD_FMT_VERSION` and goldens; SKILL.md: one line, two examples; README; ARCHITECTURE; CHANGELOG.

## 6. Tests

- Parser: a table of valid and invalid queries with positions; print and parse gives the same; a fuzz target.
- Evaluation: every key, negation, comma, both date forms at their edges (UTC), cycles in `blocks`, deleted tickets in the middle of a chain.
- Parity on a generated project: `is:ready` is `ticket ready`, `status:open` is `ticket list`, words are `ticket search`, `related:` and `child-of:` are what `task <ID>` shows.
- CLI goldens, server parity, perf. SPA: unit tests of "is this a query"; e2e: type `is:blocked`, the board shrinks, the URL keeps it, reload keeps it, an error shows, clear.

## Decisions I took (debatable first)

1. **`blocks:X` reads "tickets that block X"**, as `is:` and `has:` describe the ticket that is kept.
2. **`>7d` is "longer ago than 7 days"**, not "after".
3. **A command of its own**: `list` hides closed tickets by default and its output is frozen.

## Size

L.

## Out of scope

Autocomplete, saved queries, bulk changes over a query (TCK-adk5 can use the parser), critical path (TCK-f0k4).
