## Problem

Two descoped details from the TCK-21z0 follow-up review of the similar panel:

1. **No link affordance.** The panel marks already-linked rows (TCK-21z0)
   but a NOT-yet-linked suggestion still requires the round trip: click
   through to the relations picker, search, add. The discovery panel
   should close the loop — one click on the row puts it in `related`.
2. **The cosine bar still reads as task progress.** TCK-21z0 added the
   header count, but the numeric score lives only in the hover tooltip;
   embeddings rows should show the score beside the bar.

## Plan (`SimilarPanel.svelte`)

- Unlinked rows gain a quiet `+ related` button (`data-testid=
  "similar-link"`): POSTs `{kind: "related", other: <row>}` via the
  existing `linkAdd`, then fires a new optional `onChanged` prop (Detail
  passes `refreshLinks`, so the refetch flips the row into its marked
  state and the button disappears). Busy-locked while in flight; errors
  render inline under the header (the RelationsPanel contract — the
  server's wording verbatim). Marked rows carry no button.
- Embeddings rows render `0.81`-style mono score text beside the bar
  (`data-testid="similar-score-text"`); FTS rows unchanged (bm25 has no
  cosine scale — the scales still never mix).

## Acceptance

- Clicking `+ related` on an unlinked row POSTs the link and the row
  becomes marked after the refresh; a server error surfaces inline.
- Score text appears on embeddings rows only.
- Unit tests for both + e2e link-affordance flow against the spawned
  hermetic server.

## Gates

`just check` (incl. SPA gates + dist), Playwright, vitest; SPEC §7
similar bullet + changelog 0.4.11 + product CHANGELOG line; `just spa`
dist in the same commit.
