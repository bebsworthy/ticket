# Spec — Kanban board

Reference: SPEC §7, Q-026 (DnD, 6 columns, open/closed groups, badges, no WIP).

## Layout

```
┌─ filters: [theme ▾] [release ▾] [🔍] ──────────────────────────┐
│ IDEA   BACKLOG   TODO   DOING   │  CLOSED (3) ▸                │
│ ┌────────────┐                          done · canceled cols   │
│ │TCK-0042 ●UX│  ● = theme chip          when expanded           │
│ │Smurf in… 2Q│  2Q = open questions                             │
│ │⛓ blocked   │  ⛓ = has blocked_by                               │
│ └────────────┘                                                  │
└─────────────────────────────────────────────────────────────────┘
```

- Open group: four columns; Closed group: header row with counts, collapsed by
  default (per-session toggle, persisted in localStorage).
- Card: `ID · title (truncated 2 lines) · theme chip (color) · badges`.
  Tombstoned tickets absent (they're not a column — deleted is not a status).
- Column virtualization: only if personal-scale testing (1k+ cards) demands it;
  otherwise plain flex columns (simplicity first, measure later — note in PR).

## DnD & moves

- Pointer events implementation (no heavyweight DnD lib unless the a11y
  fallback gets expensive): drag ghost = card; drop targets = column bodies +
  column headers (append ordering irrelevant — board sorts by `num`).
- On drop: optimistic local move → `PATCH /api/tasks/:id {status}` → on error,
  revert + toast with `ApiError.message`; on 409 conflict-command shape,
  render commands (TCK-0023 contract).
- Card kebab menu: "Move to →" all six statuses (keyboard/AT path), "Open",
  "Copy ID". `closed_at` semantics are server-side (SPEC §4.1) — no client logic.

## Live updates

SSE `task` events: created → insert card; updated (status/rev bump) → refetch
ticket + move card; deleted → remove. Board list itself refetches on `link`
events (blocked badges). Gap event → full refetch (TCK-0021).

## Filters

- Theme/release selects populated from API; text filter = case-insensitive
  substring over fetched titles client-side (the board payload is one list
  response — already filtered server-side by the same params TCK-0020 exposes;
  text goes as `q` (FTS) when length ≥ 3, else substring client-side).
- URL-synced querystring (shareable board states).

## Tests (Playwright)

- Drag → status persisted (reload keeps position); failed PATCH (mocked 422)
  reverts + toast.
- Keyboard move via menu; badge rendering from fixture (blocked, 2 open
  questions); closed-group collapse/expand + localStorage persistence.
- SSE: second tab + CLI subprocess move → first tab updates (real browser
  context against spawned server).
