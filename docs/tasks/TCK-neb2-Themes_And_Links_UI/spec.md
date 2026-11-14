# Spec — Themes and links UI

Reference: SPEC §4.4/§4.5/§7, TCK-pbqq/0008 (semantics live in the store layer;
this ticket is presentation only — no business logic in the SPA).

## Theme manager

- Table: color swatch · name · slug (mono, dimmed) · description · in-use count
  (needs `GET /api/themes` to include `usage` count — add to TCK-f0ns's themes
  routes).
- Create: name (required) → slug preview auto-derived live (same derivation as
  TCK-hp54, implemented in TS **with a parity test against the Rust derivation
  via API round-trip** — derive client-side for preview, server derives for
  truth); description, color picker (`<input type=color>` + hex field).
- Edit modal: name/description/color only; slug row read-only with tooltip
  "stable identity — references keep working across renames".
- Delete: confirm step that first fetches referencers; if API returns 409 with
  details.ticket list → render list with links + "remove references first or
  reassign via ticket edits". No client-side guard duplication.

## Link picker (shared component, used by TCK-g1d6 sidebar)

```
┌ add link ─────────────────────────┐
│ kind: [blocks ▾]                   │
│ ┌ 🔍 TCK-00 or title… ───────────┐ │
│ │ TCK-jt82 Mirror auto-import    │ │  debounced 200 ms,
│ │ TCK-3td8 Conflict resolutio…   │ │  GET /api/tasks?q=&limit=20
│ └── ↑↓ · enter ─────────────────┘ │
│ [Cancel] [Add]                    │
└───────────────────────────────────┘
```

- Excludes: self, already-linked for kind; tombstoned (dimmed, unselectable,
  hint). Suggestions first: tickets sharing theme or `related` links.
- After add: response may carry the cycle warning (TCK-pbqq text in the
  envelope `details.warning` — add to API contract) → inline amber banner,
  dismissable.

## Blocked-chain line

Detail sidebar under `blocked-by`: server already returns direct blockers; add
`GET /api/tasks/:id/chain` (transitive blocked-by path, DFS, first found path
on cycles) → render `blocked by TCK-s7y9 ← TCK-gkaq ← TCK-cwd3`. Cheap, and it
makes the graph legible without a graph view (explicitly out of scope).

## Tests (Playwright)

- Theme CRUD happy paths + 409 delete refusal rendering; rename reflects in
  board chips immediately (SSE `theme` event → board refetch).
- Slug-preview parity: for 20 fixture names, client preview == server-assigned
  slug after create.
- Picker: debounce (no request storm — count network calls), keyboard selection,
  duplicate exclusion; cycle banner text golden-matched to CLI warning.
- Chain line on deep fixture; hidden when empty.
