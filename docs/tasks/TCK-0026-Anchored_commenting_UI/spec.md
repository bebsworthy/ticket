# Spec — Anchored commenting UI

Reference: SPEC §4.2/§7, TCK-0022 (ADR — this ticket implements its decision),
TCK-0013 (model/CLI parity).

## Interaction flow

```
rendered doc ──select──▶ floating [💬 Comment] ──click──▶ composer:
  ┌──────────────────────────────┐
  │ > "The cat jumps on the      │   quoted src_text (from selection)
  │ > table"  L3-C1→L6-C270      │   + computed range preview
  │ [markdown input…]            │
  │            [Cancel] [Save]   │
  └──────────────────────────────┘
```

- On Save: `POST /api/tasks/:id/comments {target, from, to, src_text, text}` —
  server-side validation is the authority (TCK-0013 rules); UI range preview is
  advisory. Server-corrected range (extraction wins) updates the highlight.
- Existing comments: underline/mark spans on the rendered doc (ADR overlay
  mechanism); click span → thread popover (text, date, status, actions:
  close/reopen, edit, remove). Closed threads render dimmed with a strike on
  the marker; count surfaces in the detail header (`open comments: 1`).
- Drifted: marker without span highlight + "(drifted)" chip in the popover —
  visible state, never hidden (SPEC §4.2).

## Editor/preview integration

Commenting targets the **read view** and the editor's **preview pane**
(TCK-0025): both render through one component `CommentableDoc { target,
content, comments }` owning selection→anchor and overlays. Commenting the
source textarea itself is out of scope (source anchors come from rendered
selections per SPEC §7; CLI covers power cases).

## Block-level fallback mode (if ADR chose it)

Selection snaps to the enclosing block; range = block's full span; `src_text` =
block text. Composer identical. Stored model unchanged (still L-C ranges) —
coarser UI, same data. Mode is a build-time constant from the ADR, not a
runtime toggle.

## SSE

`comment` events → refetch ticket comments (identity payload, TCK-0021);
highlights/threads update. Two-tab test: comment in one, appears in the other.

## Tests (Playwright)

- E2E anchor equivalence: scripted selection on fixture doc → POST body's
  `from/to/src_text` equal to expected JSON (computed once via CLI extraction).
- Lifecycle: close/reopen styling, edit updates text, remove hides (soft —
  visible with `?all=1` query param on the detail view, small "show removed"
  toggle).
- Re-anchor round trip: comment via UI → edit spec via CLI (subprocess) →
  reload → highlight moved / drifted notice.
- Never-in-mirror assertion stays green (parity suite).
