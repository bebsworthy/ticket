# Spec

One mapping from rendered text to source, for ticket texts and project documents alike (`spa/src/lib/markdown/`).

## Contract

- `extractLeaves` has no `page` option. For every text: the padding of inline code is not part of its span; a code block that is not verbatim in the source (in a list or a quote, or indented) is a `lines` leaf; text the parser gave no position is looked up.
- `alignLeaf` has no `wrapped` argument. A leaf whose source span is not what it shows skips the spaces around its line breaks and the list or quote prefix after them, also when it starts right after a line break. A leaf that is verbatim maps one to one.
- `parseCanonical` keeps its `page` argument: front matter is parsed for project documents only. Slugs, page links, raw HTML, references and footnotes stay off for ticket texts.
- Both directions use it: selection to stored span, and stored span to highlight.
- What a ticket text renders as does not change, with one exception that is this bug: a code block whose source was not found had no leaf, so the block showed the text after it and everything behind moved up by one. Such a block now shows its own text.
- Stored comments are not rewritten. A shifted one keeps its text, and its mark moves to that text.

## Tests

- `tests/pageRender.test.ts`: the soundness checks of "what the source maps to" run for both; every word round-trips (selection, span, highlight); a shifted stored span marks what it says; a ticket text with such a code block renders it.
- `tests/leaves.test.ts`: the leaf kinds over a ticket parse.
- `e2e/comments.spec.ts`: a selection in a wrapped bullet and a wrapped quote; the quote in `ticket task <ID> comment list`.
