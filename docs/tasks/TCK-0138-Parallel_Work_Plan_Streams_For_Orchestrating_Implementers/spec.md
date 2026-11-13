# Parallel work plan (streams)

## Goal

A main agent asked to "parallelize the todo backlog for N implementers" can record and follow a plan like:

- stream **A** (1, 2, 3) first;
- streams **B** (4, 5, 6) and **C** (7, 8, 9) after A, in parallel;
- stream **D** (10, 11, 12) after B and C.

The plan can be rewritten at any time. It is advisory sequencing, never a fact about the tickets.

## Model

- One **plan** per project (no named plans).
- A plan has **streams**. A stream has a name (`[A-Za-z0-9_-]+`, unique within the plan), an ordered list of ticket IDs, and a set of `after` streams.
- Order inside a stream is the work sequence.
- A stream's `after` set is a scheduling choice only. It **never** creates, removes or reads as `blocks` links.
- No `touches:` / area metadata.

## Input format

`ticket plan set` reads markdown on stdin and replaces the whole plan:

```
## A
- TCK-k3v9
- TCK-m7qa
- TCK-2fxe

## B after A
- TCK-p8dw

## D after B, C
- TCK-x4hn
```

- Heading: `## <name>` optionally followed by ` after <name>[, <name>…]`.
- Items: `- <ID>`; anything after the ID on the line is ignored (lets agents annotate with titles). Legacy ids resolve through TCK-0128's aliases; the plan stores canonical hash ids.
- Blank lines and other text between sections are ignored.
- `ticket plan` prints the same format (plus state annotations), so output round-trips through `plan set` after edits.

## Validation on `plan set`

Errors (exit 1, plan unchanged):
- unknown ticket ID, or a ticket that is deleted (open tickets in `backlog`, `todo` or `doing` are plannable);
- a ticket in two streams;
- `after` naming an unknown stream, or a cycle between streams;
- duplicate stream name; empty plan is allowed only via `plan clear`.

Warnings (printed, plan saved):
- a planned ticket that is already closed (`done`/`canceled`) — kept, counts as done;
- a ticket blocked (`blocks`) by a ticket in a later or parallel stream (the plan contradicts a dependency);
- open `todo` tickets not in any stream, listed as **unplanned**.

## Computed state (never stored)

Per stream:
- `done` — every ticket closed;
- `active` — at least one ticket in `doing`, or the stream is claimed and not done;
- `ready` — every ticket of every `after` stream is closed, and not done/active;
- `waiting` — otherwise.

The stream's **current ticket** is its first ticket that is not closed.

Tickets that change after `plan set`:
- **Soft-deleted:** counts as closed (shown struck through) so the stream can finish; `plan set` drops it with a note.
- **Purged:** removed from its stream (FK cascade).
- **Status `backlog`:** an open ticket like any other; `next --stream` returns it (the agent moves it to `doing` or claims it).

## Advisory only

The plan never moves a ticket, never rejects a move, never changes `blocks`, rank or board order. Ticket status changes simply change the computed state.

## Claims

- `ticket plan claim <stream>` records the actor (TCK-0137 actor rules) as the stream's owner. Strict, as TCK-0137's ticket claim: a stream already claimed, by anyone including the same actor, cannot be claimed again (agents may share an actor); a lost claim exits 1. One guarded `UPDATE … WHERE claimed_by IS NULL`, rows-affected is the verdict.
- `ticket plan release <stream>` drops the claim: compare-and-set on the claimant; someone else's claim is a Conflict (exit 1), an unclaimed stream a no-op.
- Claims live inside the plan: `plan set` keeps the claim of any stream whose name survives; `plan clear` drops all.
- Stream claims are independent of ticket claims/assignee (TCK-0137); `next --stream X --claim` claims the ticket as well.

## Commands

| Command | Behavior |
|---|---|
| `ticket plan` | Plan in input format with per-stream state, progress (`2/3`), current ticket and claimant; then unplanned todo tickets |
| `ticket plan set` | Replace plan from stdin (validation above) |
| `ticket plan ready` | Streams in `ready` state, unclaimed first |
| `ticket plan claim <stream>` / `release <stream>` | See Claims |
| `ticket plan clear` | Delete the plan |
| `ticket next --stream <S> [--claim]` | Current ticket of stream S. Exit codes follow `next` (exit 0 with `data.id: null` and one explanatory line when there is nothing to do): the stream is waiting (the line names the streams it waits on), done ("stream done"), or its current ticket is blocked by an open ticket, or assigned to another actor. It **never skips ahead** inside a stream. `--claim` claims the current ticket (TCK-0137); a lost claim exits 1 without trying the next ticket. Exit 2 is reserved for needs-attention (drift, unresolved sync), never for scheduling. |

All support `--json` (standard envelope). New CLI surface means goldens + `MD_FMT_VERSION` move in the same diff.

## Storage

- DB only; new tables via an append-only migration at the next free version after TCK-0137's (`plan_streams(name, position, claimed_by, claimed_at)`, `plan_stream_after(stream, after)`, `plan_items(stream, position, ticket_id REFERENCES tickets(id) ON DELETE CASCADE)`), bump `STORAGE_SCHEMA_VERSION`. All SQL in `store/`.
- `plan set` replaces in one `BEGIN IMMEDIATE` transaction.
- Not mirrored, not in git. Worktrees share it through the existing redirect (TCK-0104). Other clones don't see it — by design.
- This lands after TCK-0128, so ids are hash ids from the start; no id rewrite is needed.
- SSE: `data_version` alone announces nothing (the watcher diffs per-kind fingerprints). Add a plan fingerprint (a hash over the plan tables) and an additive `plan` change kind; the Plan view refetches on it and on any `task` event, since stream states derive from ticket status.

## API

CLI parity (`tests/parity.rs`): `GET /api/plan` (the `plan --json` data, states included), `PUT /api/plan` (the `plan set` text as the body), `DELETE /api/plan`, `POST /api/plan/streams/{name}/claim|release`, and `GET /api/plan/streams/{name}/next` (`next --stream`). Same envelope and error codes as the CLI.

## Web UI

Read-only **Plan** view: streams laid out in waves (topological layers), each an ordered column of cards with state and progress; unplanned todo tickets in a side list. Editing stays in the CLI.

## Agent skill / docs

- Add a "parallelize the backlog" recipe to the agent skill: inspect todo, group tickets that touch the same area into one stream, write the plan, start one implementer per `plan ready` stream up to N, each looping on `next --stream S --claim`; rewrite the plan when it stops matching reality.
- SPEC: new section for the plan; CHANGELOG line.

## Tests

- Parser: headings, `after` lists, annotated item lines, round-trip of `plan` output.
- Validation errors and warnings (each case above).
- State computation over status changes; claims survive `plan set` by name.
- `next --stream`: waiting, done, blocked and assigned-elsewhere all exit 0 with `data.id: null`; never skips ahead; a lost `--claim` exits 1.
- Strict stream claim: 8 concurrent `plan claim` processes, exactly one wins; same-actor re-claim loses; release CAS.
- Soft-deleted planned ticket counts as closed; purge removes the item.
- API parity for every route; SSE `plan` event on `plan set`.
- Schema migration from the previous version (TCK-0137's) with existing data.
