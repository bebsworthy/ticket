## As built (2026-11-24)

Commit `650380f`, merged into `main`.

- `components/AnswerText.svelte` wraps `MarkdownView` and lays it out as plain text: inline paragraphs, `white-space: pre-wrap`, a one-line gap between paragraphs, inherited line height, literal HTML in the text's color. A Playwright test compares each line box with a pre-wrap twin on four surfaces.
- `QuestionOutcome` and the inbox's clarify note use its `inline` form (chips, images at most 6rem tall). Its quote marks are CSS, around a text with no block and no image, so they are no longer in `textContent`.
- `DecisionPanel` (both strips) and the ticket tab's answer block use the block form, with cards.
- `questionMarkdown(view)` (`lib/questions.ts`) lists every rendered text; the inbox and the question page use it to decide whether to fetch assets.
- SPEC 0.9.48. No CLI, golden, schema or `MD_FMT_VERSION` change.
- Gates: `just check`, `cargo test --features embeddings`, `just e2e` (234 passed, 4 skipped). Light, dark and 390px checked.

Known, not from this ticket: Bits handles an outside press about 10 ms late, so a viewer opened within a few frames of closing another is closed again (noted in CONVENTIONS). On the question page, a just-sent answer that is the first text to mention an asset has no asset map until the refetch lands.
