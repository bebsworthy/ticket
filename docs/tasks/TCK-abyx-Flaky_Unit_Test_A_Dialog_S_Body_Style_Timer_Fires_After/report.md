## Result

No bits-ui timer outlives its test file: `spa/tests/setup-dom.ts` ends every file with a 30 ms wait, longer than the 24 ms reset and made after it, so it always fires later.

## Shown by

A vitest environment that stays alive 100 ms after its teardown (`--environment`, not kept) makes it certain. Before: `document is not defined` in exactly `assetViewer.test.ts` and `leave.test.ts`. After: 79 files, 1,432 tests, no error.

## Decisions made on the way

- In `setup-dom.ts` rather than `helpers.ts`: every file runs it, also those that import no helper.
- Not touched: tests that hit their 5 s limit at a machine load above 40 (`allQuestions`, `pageRender`). They pass on a rerun.
