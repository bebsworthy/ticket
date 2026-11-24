## Contract

- **Fires** when a ticket starts with open blockers: a status change into
  `doing` (`move`, `update`, `task new --status doing` under a blocked parent,
  the API's POST and PATCH) and every `claim`, also of a ticket already in
  `doing` (someone new starts on it). A same-status write, an import, an
  adoption and a restore do not.
- **Blockers** are the `blocked` reasons of the one readiness rule (SPEC §4.4,
  `store/readiness.rs`): inherited ones included, with `via`. Blocking
  questions and assignees are not part of it (the ticket asks for blockers).
- **Shape:** `Advice` of kind `open_blockers`:
  `data: {id, blockers: [{kind: "blocked", blocker, via}]}`, the readiness
  reasons verbatim. Markdown mode, on stderr:

      warning: KITE-x has 2 open blockers: KITE-a, KITE-b (via KITE-p).
        Look first:     ticket task KITE-a

- Never blocks; exit code and HTTP status unchanged; the key is absent when
  nothing fired.
- `next --claim` (and `--stream`) hands out ready tickets only and judges that
  again in the claim's transaction, so it has nothing to say. `plan claim`
  takes a stream, not a ticket.
- **SPA:** the toast of a move into doing (drag, menu, digit key, bulk, the
  detail page's status, a lane's `+`) says `Blocked by A, B (via P).` (bulk:
  `2 have open blockers.`, one: `X is blocked by …`) after Undo with an
  `Open blocker` action (`Open <ID>`, the first, when there are several). The
  board opens the peek, the detail page goes to the ticket.

## Tests

- `tests/cli/open_blockers.rs`: each path, JSON twin, via, silence (closed or
  deleted blocker, other statuses, reorder, `next --claim`), questions do not
  count, shared channel with the parent rule.
- `tests/server/api/tasks.rs`: PATCH 200 with the object.
- `spa/tests/advice.test.ts` (words, board, bulk, detail) and `spa/e2e/open-blockers.spec.ts`.
