# Spec — Links between tickets

Reference: SPEC §4.4.

## Storage rules

- `blocks(blocker, blocked)`: `link add blocks B` on A inserts `(A, B)`;
  `link add blocked-by B` on A inserts `(B, A)` — same table, sugar only.
- `related(a, b)` normalized to `a < b` lexicographically at insert.
- Validation: both IDs exist in this project (and not deleted — linking to a
  tombstoned ticket errors with a `--all` hint), `A != B`, no duplicate edge.
- Delete/purge cascade handled in TCK-5qdz (soft delete keeps links; purge removes).

## Cycle warning

After any `link add blocks*`, run DFS from the new edge's head over `blocks`.
If a cycle is found, append to the output:

```
⚠ blocks cycle detected: TCK-cwd3 → TCK-5qdz → TCK-cwd3
```

Never an error (SPEC §4.4). DFS bounded by node count; personal scale ⇒ trivial.

## `links` view

```
# TCK-k05c · links

blocks:      TCK-px0y (Drift detection…), TCK-jt82 (Mirror auto-import)
blocked-by:  TCK-s7y9 (Document hashes…)
related:     TCK-jt82 (Mirror auto-import)
```

Titles inline so agents don't re-fetch. JSON mode: three arrays of
`{id, title}`.

## Tests

- Sugar equivalence: `A link add blocked-by B` ≡ `B link add blocks A`.
- Related normalization from either direction; duplicate via reversed args rejected.
- Cycle detection on 2-cycle and 4-cycle; DAG silence.
- Tombstoned target errors; purge leaves no dangling edges.
