# Analysis (code)

**The complaint, precisely: approving a suggestion is the only question action
that commits on a single click — no selection stage, no confirm.** Two surfaces:

1. **Questions inbox** (`/:code/q`, Questions.svelte:187-203): an expanded open
   row renders one "Approve" button per unapproved suggestion; the click calls
   `questionApprove(...)` immediately (POST commits, the row flips to answered).
2. **Detail -> Questions tab** (Detail.svelte:770-781): same shape — a
   `question-approve` button per suggestion -> `approveSuggestion(view, n)` ->
   `questionApprove`, one click commits.

Every sibling action is guarded; approve is the odd one out:

- **Answer** is two-step by construction (write text -> Answer button), and
  overwriting an existing answer gets a `confirm()` (single answer slot, v1).
- **Resolve** gets a `confirm()`.

Approve is also the highest-stakes of the three: the approved suggestion is the
human's decision that the agent consumes to continue work — a mis-click sends
the agent down the wrong path. Recovery exists but is non-obvious:
`isApprovable` (lib/questions.ts:60) keeps an unapproved suggestion approvable
until the question is resolved, so a mistaken approve can be replaced via the
Detail tab, or overwritten by typing an answer (with confirm). Nothing in the
inbox advertises either path once the row flips to answered.

## Fix shape (per the ticket: "select .. submit")

Click a suggestion **selects** it (radio-like: one selection at a time, visible
selected state); a single **Approve** submit button (disabled until a
selection) commits. Applied to both surfaces so the two stay in step.

- A11y: the suggestion list becomes a radio group (`role="radiogroup"` /
   `role="radio"` + `aria-checked`, or native radios) so AT hears the
  selection; the submit is a plain button.
- Keyboard: arrows move the selection, Enter submits, Escape clears — or keep
  Tab order simple: radio group is one Tab stop, submit the next.
- Existing patterns to mirror: the inbox's `drafts`/`busy`/`errors` per-row
  state maps to a per-row `selectedSuggestion` state.

## Test impact

- `spa/tests/questions.test.ts` (vitest) and `spa/e2e/questions.spec.ts` drive
  approve flows by clicking "Approve" directly — they must become
  select-then-submit (and gain the mis-click regression: a click on a
  suggestion alone must NOT commit).


# What shipped (2026-08-28)

Select..submit on BOTH surfaces, radios + one disabled-until-selected
Approve button:

- `spa/src/routes/Questions.svelte` (inbox) — `inbox-suggestion` picks
  (role=radio, aria-checked, arrows move the selection), `inbox-approve`
  submit; picking clears nothing, committing clears the selection.
- `spa/src/routes/Detail.svelte` (Questions tab) — `question-suggestion-pick`
  picks + the `question-approve` submit (single button; the per-suggestion
  buttons are gone). Multi-approve on answered questions and the re-approve
  guard unchanged. Keyboard: ArrowUp/Down select among approvable rows and
  move focus with them.
- Aria refinement over the plan: the group is `role="radiogroup"` with
  `aria-checked` rows (buttons remain Tab-reachable; approved rows render
  static inside the same list).
- Tests: vitest flows updated (bare pick never POSTs, submit disabled until
  selection, guard + multi-approve via select+submit) + a new inbox-route
  vitest and a new inbox e2e (mis-click leaves the question open
  server-side; submit approves the SELECTED suggestion, "2 (1 approved)").
- Gates: vitest 22/22 in questions.test.ts, playwright 46/46, `just check`
  green. Live-verified on KITE (q-000005 on KITE-0009): pick did not
  commit; submit approved the second suggestion, row flipped to answered.
