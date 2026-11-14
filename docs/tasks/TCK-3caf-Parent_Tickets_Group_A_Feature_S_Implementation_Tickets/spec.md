# Implementation contract (pinned before the build)

The backend leg and the SPA leg build against this. Where it is silent, follow the nearest existing pattern (`blocks` links, TCK-g9rz badge fields, TCK-qzad satisfied-blocker rule) and record the choice in SPEC.

## Model
- One parent per ticket, stored on the child. `children` is derived on read and never stored. Recommended storage: a new table keyed by the child (`child` PRIMARY KEY, `parent`). Migration v9, bump `STORAGE_SCHEMA_VERSION`, all SQL in `store/`.
- Like other links, parent ops never touch the ticket row: no `modified_at` bump and no revision change (the TCK-s7y9 invariance in `store/links.rs`).
- Validation: both ids exist, are live and are in this project; no self-parent; a **cycle is refused** (Invalid, exit 1, with the path in the message), unlike `blocks`. Nesting is allowed.
- Setting a parent on a ticket that has one **replaces** it; the output says `replaced parent <OLD>`.
- Soft delete keeps the edge (it is ignored in counts); purge removes it, as with other links.

## Status rule
- Open status order: `idea < backlog < todo < doing` (board lane order). Closed: `done`, `canceled`.
- `suggested_status(parent)`: `null` when the parent has no live children. Otherwise, the most advanced status among its open live children. With no open children: `done` if any child is done, else `canceled`. Children in an unknown status don't count.
- Mismatch = parent has children and `status != suggested_status`.

## Messages (CLI stderr, exit stays 0; JSON `data.warnings` strings)
The fix commands use the real syntax `ticket task <ID> move <status>`.
1. Parent moved to a closed status while it has open children:
   ```
   warning: P closed with N open children: C1, C2.
     Reopen it if the feature is incomplete: ticket task P move <suggested>
     Or make a child a plain relation:       ticket task C1 link remove parent P
                                             ticket task C1 link add related P
   ```
2. A child change leaves the parent with no open children while the parent is still open:
   `note: C closed — P has no open children left (k/n closed). Close it if the feature is complete: ticket task P move done` (`canceled` when that is the suggestion).
3. A child change moves the suggestion to an open status that differs from an open parent's status:
   `note: C moved to S — its parent P is in PS. Move it to match: ticket task P move S`
4. A child opens (reopened, created open, or linked while open) under a closed parent:
   `warning: C is open but its parent P is PS. Reopen it: ticket task P move S`

**What fires:** child-side changes only — a status move (`move`, an `update` with status, API PATCH), `task new --parent`, `link add|remove parent`, child delete/restore. A message fires only when the parent's suggestion changes and no longer matches the parent's status. **Moving the parent itself** fires only message 1, and nothing else.

**Structured twin:** mutation JSON responses (CLI `--json` and API) also carry `data.parent_hint` (absent when nothing fired): `{ "parent": "P", "parent_status": "PS", "suggested_status": "S", "kind": "close" | "match" | "reopen" | "open_children", "open_children": ["C1", …] }`. The SPA builds its toast buttons from it.

## CLI (frozen tree, so goldens and `MD_FMT_VERSION` move together)
- `ticket task new --parent <ID> <TITLE>`
- `ticket task <ID> link add|remove parent <OTHER>` (kind `parent`: "OTHER is this ticket's parent"; `LinkKind::NAMES` gains it).
- `ticket list --parent <ID>`: direct children only.
- `task show` links line gains `parent: P` and `children: C1, C2 (k/n done)`; empty parts render nothing, as today.
- The `task <ID> links` view gains `parent` and `children`.
- `brief` gains a `## Parent` section (title, status, description, and spec capped at ~4,000 chars with a `… (truncated)` marker), followed by sibling children with status. Children of the briefed ticket are listed in its links section.

## Mirror
- Child frontmatter `parent: <ID>` (empty when none), placed beside `blocks:` / `related:`. Hand edits import like `blocks:`: a bad id is a conflict, never a silent drop. Children are not written to the parent's frontmatter.

## Wire (API)
- `GET /api/tasks` rows and `ticket list --json` rows (one core) gain `parent: string|null`, `children_open: number`, `children_total: number` (live children only) and `suggested_status: string|null`. No per-row query blow-up: the perf budgets must hold.
- `GET /api/tasks?parent=<ID>` filter.
- `GET /api/tasks/{id}` detail gains `parent: {id,title,status}|null` and `children: [{id,title,status}]` (in `num` order), consistent with how the detail payload carries its links today.
- Link add/remove endpoints accept kind `parent`. The create endpoint accepts `parent`.
- Mutation responses (PATCH status, create, link ops, delete/restore) carry `warnings` + `parent_hint` as above.
- SSE: parent link changes publish like other link events, and the watcher's link fingerprint covers the new table, so CLI writes reach open browsers.

## SPA
As in the description's "UI breakdown". No new dependency. Toasts gain a second action slot, and the board's bulk move collects at most one hint per parent.
