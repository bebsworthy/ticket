## Problem

The similar panel (TCK-pkdn) only filters out the current ticket — a
well-connected ticket's suggestions are routinely ALL already linked. In the
reviewed screenshot, 5/5 `similar` rows were duplicates of the `related`
list: the discovery panel had zero discovery value exactly where it matters
most. Secondarily, the cosine score bar reads as task progress and the
header gives no hint how many rows follow.

## Plan (`SimilarPanel.svelte` + `Detail.svelte`)

- New optional prop `links?: LinkIds | null` — Detail passes
  `show.data.links`. A row whose id appears in ANY link list renders dimmed
  (`.linked`) with an `already ${kind}` marker (`already related` /
  `already blocks` / `already blocked-by`) instead of being hidden — the
  panel keeps its length stable and the duplicate is explicit. Marked rows
  stay clickable (navigation is still useful). `data-linked` attribute for
  tests.
- Header becomes `similar` + a count span (the relations h4 idiom):
  `similar <span class="count">N</span>`, N = visible rows. Tests that pin
  the bare `similar` text move with the change (e2e/similar.spec.ts,
  tests/detail.test.ts).

## Acceptance

- Rows already linked as any kind are visibly marked, never hidden; rows
  linked as blocks/blocked-by say so, not "already related".
- Panel without the prop (existing unit mounts) renders exactly as before.
- Unit tests for marking + count; pinned-text tests updated.

## Gates

`just check`, Playwright e2e, rebuilt `spa/dist` in the same commit. SPEC §7
similar-panel bullet + SPEC changelog entry + product CHANGELOG line.
