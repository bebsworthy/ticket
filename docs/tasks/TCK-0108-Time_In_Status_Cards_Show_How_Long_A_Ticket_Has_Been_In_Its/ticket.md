---
id: TCK-0108
title: 'Time in status — cards show how long a ticket has been in its current status'
status: done
theme: web-ui
release:
created: 2026-10-24T16:26:34Z
modified: 2026-10-24T18:19:02Z
closed: 2026-10-24T18:19:02Z
status_changed: 2026-10-24T18:19:02Z
history:
- todo@2026-10-24T16:26:34Z
- done@2026-10-24T18:19:02Z
revision: fbb5b25593359a80
blocks: []
related: [TCK-0118]
parent:
---

# Description

Board cards show the ticket's age since **creation** (`compactAge(created_at)`, TicketCard.svelte). That number is rarely useful: for a `doing` or `todo` card the owner wants to know how long it has been **waiting in that status**; for a done/canceled card, how long ago it was **closed**. Creation age also contradicts the closed columns' order — they sort by `closed_at` DESC (q-000019), so a ticket closed today but created months ago tops the column reading `3mo`.

## Closed statuses — no backend change

`closed_at` is already on every list row. Done/canceled cards show the age since `closed_at`, tooltip `Closed <stamp> · created <stamp>`.

## Open statuses — needs a new timestamp

Nothing records when a ticket entered its current status: the `tickets` row has only `created_at`, `modified_at`, `closed_at` (store/schema.rs) and there is no status history. Required:

- New column (working name `status_changed_at`) — append-only migration, bump `STORAGE_SCHEMA_VERSION`.
- Stamped on every status change path: PATCH / board drag, `task update`, `task move`, reopen, bulk moves, and status changes imported from the markdown mirror (`ticket sync`). A same-status write (rank-only drag, edit) must NOT restamp it.
- Exposed on list rows (`GET /api/tasks`, `ticket list --json`) and `task show`.
- Card: age since `status_changed_at` for every status; tooltip carries the absolute stamps (local time — see TCK-0107).

## Design decisions

1. ~~Mirrored or database-only?~~ **Decided (q-000028): mirrored in frontmatter + revision-covered**, following the `closed_at` precedent. No `MD_FMT_VERSION` bump for the frontmatter line alone (files lacking it import and take the backfill, like `priority:` in 0.4); a hand edit of `status:` without the stamp stamps import time.
2. **Backfill (q-000029): `modified_at`** for existing tickets (accepted: wrong when a ticket was edited after its last move).
3. **CLI (q-000030): board + JSON rows only** in v1 — markdown output unchanged, no contract change.
4. **`closed_at` (q-000031): keep both** — `closed_at` keeps its sort/semantic role; `status_changed_at` is stamped on every move (they coincide on close).

Done when: cards in every column show time in current status; the stamp survives every status-change path (tests per path, incl. sync import); `just check`, embeddings leg, Playwright, and `scripts/e2e-loop.sh` green (mirrored — q-000028); SPEC + CHANGELOG in the same commit.
