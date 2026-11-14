## Problem

More sidebar-metadata noise from the same review:

1. **The `release` input silently swallows junk.** `onchange` parses and an
   unparseable non-empty value does nothing — no PATCH, no feedback; the
   field keeps showing the typo as if it were saved.
2. **Inconsistent empty states.** The theme select says `— none —` while the
   release input's placeholder is bare `none`.
3. **Zero-information `none` rows.** Empty blocks / blocked-by / related
   lists each render a quiet `none` line — noise that contradicts the
   repo's own TCK-7t5y precedent ("a zero-count chip is noise — not
   rendered").

## Plan

- `Detail.svelte`: on unparseable non-empty release input, snap the field
  back to the wire value (`formatRelease(ticket.release)`) — the visible
  state always equals stored state. Placeholder becomes `— none —`.
- `RelationsPanel.svelte`: drop the per-list `none` lines. A group with no
  links renders nothing (not even the h4); when ALL three lists are empty
  the panel shows one quiet invitation line under the header
  (`data-testid="relations-empty"`, e.g. `no links yet — + add to link
  this ticket`). The blocked-by chain line still renders whenever a chain
  exists.

## Acceptance

- Junk release input leaves both the stored value AND the visible field on
  the wire value (unit test asserts the snap-back).
- Fresh ticket: no `none` lines; one invitation line. Partly-linked ticket:
  only non-empty groups render.
- Existing picker/chain/e2e flows unchanged.

## Gates

`just check`, Playwright e2e, rebuilt `spa/dist` in the same commit. SPEC §7
link-management bullet + SPEC changelog entry + product CHANGELOG line.
