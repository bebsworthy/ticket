# Spec — Q&A panel

Reference: SPEC §4.3 (lifecycle), §7, TCK-0015 (CLI parity).

## Ticket tab layout

```
## Questions · TCK-0042

▼ q-000045 · OPEN                                     2026-08-24 12:00
  Should the mirror regenerate on every write or debounce?
  ○ Every write — simpler, always consistent      [Approve]
  ○ Debounced 500ms                                [Approve]
  ┌ or answer directly: ………………………………   [Answer] ┐

▸ q-000031 · ANSWERED  (2026-08-24 14:10) — expand
▸ resolved: q-000012, q-000020 (collapsed list)
```

- Suggestions render as radio-looking rows but approvals are checkboxes in
  disguise (multi-approve legal — SPEC §4.3). `[Approve]` toggles persisted
  approval; an approved row shows ✓ + fills.
- Answer composer: textarea → `POST …/answer {text}`; when an answer exists,
  composer pre-filled with it + confirm-on-overwrite (v1 single slot).
- `answered` block: question + ✓-marked suggestions + answer blockquote +
  `[Resolve]` button tagged `agent action — force close` (guarded confirm).
- Ordering: open (oldest first), answered, resolved collapsed to id chips.

## Project inbox (`/:code/q`)

`GET /api/tasks?…` + per-ticket questions is chatty; add `GET /api/questions?
status=open|answered` (server-side join, oldest first) to TCK-0020's table —
one call for the inbox. Rows: `q-000045 · TCK-0042 title link · age · excerpt`;
click → ticket detail with the tab anchored (`/:code/t/TCK-0042?tab=questions&
focus=q-000045`, highlight pulse). Badge count in the nav ("Q 4").

## Empty-state copy (the loop, taught in-product)

> No open questions. When your coding agent needs a decision, it runs
> `ticket task <ID> question add` — questions land here, you approve a
> suggestion or write an answer, and the agent picks it up with
> `ticket task <ID> question list --status answered`.

## SSE

`question` events refetch the tab/inbox. Cross-tab e2e included below.

## Tests (Playwright)

- Loop e2e: CLI (subprocess) `question add` → inbox shows → approve suggestion
  → CLI `question list --status answered` sees it → CLI `resolve` → web
  collapses. The full concept loop in one test.
- Multi-approve, answer-overwrite confirm, force-resolve guard.
- Inbox aggregation correctness across 3 tickets with mixed statuses; badge
  count; deep-link focus pulse.
