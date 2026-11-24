# Claim leases

A lease is a time limit on a claim. It is a fact of the live database: never in
`ticket.md`, never in the revision, and it never moves `modified_at`. Other
clones see the assignee, not the lease.

## Contract

- `task <ID> claim --ttl D`, `next --claim --ttl D`, `next --stream S --claim --ttl D`.
  `D` is a whole number and a unit: `90s`, `30m`, `4h`, `2d`; at most 30 days.
- Project default: `claim_ttl = "4h"` in `.ticket/config.toml` (no line = off).
  It applies to agent actors only; a human's claim expires only with `--ttl`.
- `task <ID> heartbeat [--ttl D]`: the holder moves the expiry to now + the
  lease's ttl (or D). No mirror write. Without a lease it needs `--ttl`. A late
  heartbeat revives a lease nobody took. Anyone else: conflict, exit 1.
- `task <ID> reclaim [--ttl D]`: takes a claim whose lease has expired, in one
  transaction. Not expired, no lease, not held: conflict, exit 1. New ttl: D,
  else for an agent the project default, else the old lease's; a human gets no
  lease without D.
- Plain `claim` stays strict. On an expired lease it exits 1 and names `reclaim`.
- Leaving doing (close included), unclaim and any change of holder clear the lease.
- Exit codes stay 0/1/2. Every lost race is exit 1 `conflict` with
  `details.claim: "lost"`; that key is the distinction, now in SPEC.
- Readiness: an expired lease is not an assignment. The assigned reason carries
  the expiry. `next`/`ready` still read one column; on a column other than doing
  they name expired leases beside the queue (note / footer, `expired_leases` in
  JSON) instead of mixing half-done work into it. `--status doing` and
  `--stream` hand such a ticket out, and `--claim` there takes it over.
- JSON: `claimed_at` (while assigned) and `lease: {ttl, expires_at}` on the
  ticket, only when known. Show: `· lease until T` / `· lease expired T`.
- API: `ttl` in the claim body; `POST …/heartbeat`, `POST …/reclaim`.
- UI: card and detail say since when a ticket in doing is held, when its lease
  ends, and mark an expired one. They tick without a refetch.

## Storage

Schema 25: `tickets.claimed_at`, `lease_ttl`, `lease_expires_at`. Backfill:
`claimed_at = status_changed_at` where assigned.

## Tests

Store: lease set/cleared, heartbeat holder-only and no bump, reclaim verdicts,
concurrent reclaims with one winner, readiness. CLI: verbs, config default, no
mirror churn, exit codes. API parity, SSE on a heartbeat from the CLI,
migration, card and detail.
