Slice of TCK-1re7. Written 2026-11-24 from a read of the code at 458251f. Paths are under `crates/ticket/src/` unless they start with `spa/`. Line numbers move.

- A **Report** tab between Spec and Comments on the ticket page, the same pane as Spec: read, edit, unsaved and stale marks, text selection to comment, `e` to edit. Empty: "No report yet" and the `report template` command.
- `spa/src`: `ContentTarget`, `EditorTab` and the comment target unions gain `report`. Two-way tests become three-way: `Detail.svelte` 310, 312, 346, 568 and 581 (a save must rebase **both** other panes), 667, 724, 778, 786, 1754; `CommentableDoc.svelte:635`; `commentDoc.ts:106`.
- The sidebar shows the report hash when non-empty. The search palette labels `report` hits.
- Tests: unit tests for the pane and comment rank; `just e2e` (write, comment, reload, phone width); `just e2e-release`.
