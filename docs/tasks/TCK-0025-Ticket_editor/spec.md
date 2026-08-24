# Spec — Ticket editor

Reference: SPEC §6 (content semantics), §7, TCK-0020 (`PUT desc|spec`), 
TCK-0014 (re-anchor report), SPEC §10 (last-write-wins).

## Layout

```
┌──────────────────────────────────────────────┬───────────────┐
│ TCK-0042 · Implement the smurf…   [DOING ▾]  │ status   ▾    │
│ [Description][Spec][Questions (2)]           │ theme    ▾    │
│ ┌─────────────────┬─────────────────┐        │ release  [2]  │
│ │ source (mono)   │ preview         │        │ created  …    │
│ │                 │                 │        │ modified …    │
│ └─────────────────┴─────────────────┘        │ rev e0f5aa42  │
│ [Revert] [Save ⌘S] · 96 lines                 │ ── links ──   │
│                                              │ blocks: + add │
└──────────────────────────────────────────────┴───────────────┘
```

- Source pane: textarea with mono font + tab support (CodeMirror only if the
  ADR/TCK-0022 work makes it free — plain textarea is the floor).
- Preview: shared `MarkdownView` (TCK-0023), rendering the **canonicalized**
  draft (client applies the newline rules of TCK-0005 so what agents/humans
  see matches what lands).
- Metadata sidebar edits = `PATCH` immediately on change (with optimistic
  rollback like the board); content edits are explicit Save.

## Save flow

`PUT /api/tasks/:id/spec {content}` → response envelope includes the mutation
summary (TCK-0020 returns `changed` + `comments: n re-anchored, m drifted`);
editor surfaces it as a post-save toast + updates hash display. Errors keep
the draft (never lose keystrokes; draft persisted to localStorage per
ticket+tab as crash guard, cleared on successful save).

## Concurrency etiquette (within last-write-wins)

- SSE `task`/`comment`/`question` for the open ticket while a pane is **clean**
  → silent refetch. While **dirty** → banner offering "reload sources"
  (draft preserved in the editor panes; metadata sidebar always live).
- Route/tab leave with dirty pane → confirm (native confirm acceptable v1).
- ⌘S/Ctrl+S bound; Save disabled when not dirty; Esc = blur/revert-preview.

## Relations panel

- Three lists (blocks/blocked-by/related) with title chips; "+ add" opens
  picker (search by id/title over `GET /api/tasks?limit=0`+`q=`), kind select;
  remove = `DELETE /api/tasks/:id/links`. Cycle warning from the API error/
  warning channel renders inline (TCK-0007 text verbatim). Panel component
  shared with TCK-0028 (it embeds the same thing in a manager view).

## Tests (Playwright)

- Round-trip: type markdown incl. fenced code + CRLF paste → save → reload →
  byte-equal (canonical) + preview matches.
- Dirty guard + external-change banner (CLI subprocess writes while editor
  dirty — banner, draft intact).
- Save toast shows re-anchored counts when fixture had comments.
- Picker add/remove link reflected in panel + board badge (SSE).
