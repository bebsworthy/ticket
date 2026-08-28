## Goal

Board shows what's actionable: a "ready" toggle (open ∧ unblocked, priority order) and ⛓ badges that name their blockers on hover.

## Ground truth (verified against code)

- The list payload carries no link data (`Ticket` wire = 16 scalars, types.ts:23-41); the card ⛓ badge rides per-card `/api/badges/<id>` fetches (TicketCard.svelte:65-78) and its title is the generic "blocked by another ticket".
- `blocks (blocker, blocked)` (store/schema.rs:49-53); `Store::ticket_link_entries` already joins titles for the CLI view (store/links.rs:153-179).
- No `GET /api/links` list endpoint exists; `link` SSE events already sweep `/api/tasks` (feed.svelte.ts:303-309) — no feed changes needed.

## Design

**Definition**: `ready(t)` := open AND NOT EXISTS an edge from an active blocker (blocker not done/canceled, not soft-deleted). Direct edges only. Done/tombstoned blockers do not block. Rationale: otherwise nothing downstream of shipped work is ever ready.

**Server (one round-trip, two additions to `GET /api/tasks`, zero CLI byte change)**:
1. `?ready=1` query param → `TicketFilter::ready: bool` → one `NOT EXISTS` clause in `filter_clauses` (store/tickets.rs:1060-1089); `count_tickets` shares the clauses so totals stay honest (no client-side filtering — it would lie under the 50/group window).
2. Row annotation `blocked_by: [{id, title, status}]` added in a new API-layer wrapper (post-processing precedent: `filter_rows_by_title`, api.rs:605-628), NOT inside `list_with`'s JSON — `ticket list --json` and all goldens stay frozen. One extra `blocks JOIN tickets` pass, grouped in Rust.

**SPA**: `?ready=1` rides BoardFilters (boardFilters.ts) with URL serialization per the sort/group precedent (serialize only when on, lenient parse); toggle `filter-ready` in the filter bar; card tooltip `title="blocked by <ID> · <title>; …"` from the annotation (native-title house rule, TCK-0050 precedent). Composes with `?group=` and sort.

**SPEC**: §4.4 readiness semantics; §7 `?ready=` + annotation. No schema migration, no golden churn.

## Test plan

- Rust store: ready truth table (unblocked / open blocker / done blocker / tombstoned blocker / related-only), count consistency.
- Rust api: `?ready=1` membership + annotation shape; absent param unchanged; negative pin that `ticket list --json` rows carry NO `blocked_by`.
- SPA unit: filters round-trip; tooltip text builder; e2e: seed links via CLI (`task <B> link add blocks <A>`), ready view membership, tooltip title, link remove flips within SSE budget.

## Sizing

M, full-stack, 3 commits (server / SPA / e2e). No schema change.

## Open questions

Q1 (filed): adopt TCK-0062's "no unresolved questions" clause in the ready definition now, or blockers-only in v1?
