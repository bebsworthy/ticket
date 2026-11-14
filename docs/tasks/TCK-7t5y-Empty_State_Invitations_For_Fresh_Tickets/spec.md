## Goal

A brand-new ticket's detail page should teach the loop, not stare back: it
renders an empty bordered box ("0 lines"), a facts line counting zeros ("0
open comments 0 open questions"), and a Questions (0) tab (audit F5) — while
the questions inbox empty state is the house exemplar.

## Fix

- **Description/spec empty state**: when the active pane's canonical content
  is blank (`trim()` — whitespace-only counts; the Spec pane included; a
  restored dirty draft forces the editor open, so it can never hide behind
  this), the read view renders an invitation inside `editor-read` instead of
  the empty box: "no description yet — what does done look like?" (spec pane:
  "no spec yet — …"), an Edit button opening the same editor session, and the
  dim CLI line with the REAL id (`ticket task <ID> desc set` / `spec set`).
  The "N lines" chip stays home while the invitation shows.
- **Zero-count meta chips**: the "N open comments" / "N open questions" fact
  chips render only when their count is > 0 — not rendered at all, never
  display:none (the Board zero-column precedent).
- **Questions tab**: softened, NOT hidden (deep links `?tab=questions&focus=…`
  still land on an activatable tab): the label carries the ` (N)` suffix only
  when N > 0, else a bare "Questions".

## Acceptance criteria

- Fresh ticket (empty desc/spec, no open questions, no comments): the
  `editor-empty` invitation shows with headline + Edit + real-id CLI hint;
  `editor-lines` absent; both count chips absent; the tab reads exactly
  "Questions".
- The invitation's Edit opens the editor; a save round-trips back to the read
  view and the invitation is gone (lines chip returns with the real doc).
- Non-empty tickets: no invitation, "N lines" chip present, count chips
  present when their counts are > 0.
- Whitespace-only canonical content counts as empty.
- vitest: four new detail empty-state tests; e2e: comment lifecycle asserts
  chip ABSENCE at zero, a fresh EDT-0003 detail test round-trips out of the
  invitation, and the board composer test rides along an invitation check on
  the title-only BRD-0006.
