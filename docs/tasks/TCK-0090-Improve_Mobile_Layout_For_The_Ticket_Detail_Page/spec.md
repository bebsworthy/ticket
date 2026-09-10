# Stacked detail page: content first (invert the TCK-0078 metadata-first order)

## Summary

On stacked viewports (≤ 60rem) the detail page renders the sidebar
(metadata, links, assets, similar, sync) ABOVE the identity + document
block, so the first screenful is theme/release dropdowns and the ticket's
title/description start below the fold. Invert the stacked order: content
leads, the sidebar stacks below the document. Desktop is untouched.

**Scope ruling (Boyd, 2026-09-10):** minimal inversion only. No sidebar
redesign, no collapse/disclosure variant, no breakpoint changes. The
broader "rethink the UI for narrow windows" from the description is out
of scope here (split later if wanted).

## Background — what this supersedes

- TCK-0078 (F8/R6, 2026-08-29) deliberately ordered the sidebar first on
  stacked layouts (`order: -1` on `.side`) because its audit found
  metadata/similar/sync unreachable below the ENTIRE document. R6 offered
  two options — collapsed `<details>` by default OR reorder — the reorder
  shipped.
- Twelve days of dogfooding: the reorder trades one burial for another.
  Opening a ticket now buries the title/description — the primary
  content — below a screenful of secondary controls. This ticket
  supersedes TCK-0078 R6's ORDERING clause only. R6's other clause (the
  sticky edit action bar) is unchanged and must keep passing.
- Why plain inversion is acceptable for the original F8 worry: the header
  status control (D1/TCK-0033) keeps the most common meta edit reachable
  without scrolling; paste-attach works regardless of scroll position;
  theme/release/links-assets-similar become deliberately
  below-the-document surfaces on phones — read-first, edit-rarely.

## Requirements

R1 **Stacked order.** At ≤ 60rem the detail page renders, top to bottom:
ticket header (id / status / title / facts) → tabs (Description / Spec /
Questions) and document → sidebar (metadata, links, assets, similar,
sync). Implementation: delete the `@media (max-width: 60rem)` block that
sets `.side { order: -1 }` (`spa/src/routes/Detail.svelte:1383-1393`),
so stacked order equals DOM order. No other style or layout change.

R2 **Desktop unchanged.** Above 60rem keeps the two-column grid
(`minmax(0, 1fr) 18rem`, main left, sidebar right).

R3 **Sticky Save survives.** The ≤ 45rem sticky edit action bar
(TCK-0078 F6/F8) keeps Save visible without scrolling in edit mode. It
is a separate rule block (`spa/src/routes/Detail.svelte:1606-1626`) and
must not be touched.

R4 **Tests tell the new story.** Rewrite the
`spa/e2e/mobile.spec.ts` "stacked detail" test (line ~223): assert the
document block (`detail-title` / `editor-tabs`) renders ABOVE
`detail-sidebar` (inversion of the old `sideBox.y < mainBox.y`
assertion), and keep the sticky-Save viewport assertions verbatim.
Update the test name and the "(F8)" comment to reference this ticket's
supersession.

## Non-goals

- Collapsing metadata into a `<details>` or any sidebar content redesign.
- Breakpoint changes: 60rem (stack) and 45rem (sticky bar) stay as-is.
- Board page, shell header, touch targets (TCK-0078 territory, closed).
- Real-device serve access / networking (TCK-0079).
- SPEC.md — SPA layout details are not part of the behavioral spec; the
  supersession note lives in this spec, the commit message, and the
  updated test comment.

## Test plan

1. `cd spa && npx playwright test` — full suite green, including the
   rewritten stacked-detail test (iPhone 13 emulation, hermetic MOB
   fixture).
2. `just check` — green, including SPA gates (CSS-only change: vitest
   units and the initial-JS budget are expected untouched).
3. Optional manual probe: hermetic `ticket serve` at a 390px viewport —
   first screenful shows id/status/title/tabs/description; the sidebar
   follows the document.

## Definition of done

- R1–R4 hold; both suites above green.
- One commit: `feat(TCK-0090): stacked detail page leads with content`
  (message notes it supersedes TCK-0078 R6's ordering clause).
- CHANGELOG line for the visible layout change.

## Sizing

~11 deleted lines in `Detail.svelte`, ~15 rewritten lines in
`mobile.spec.ts`, 1 CHANGELOG line.
