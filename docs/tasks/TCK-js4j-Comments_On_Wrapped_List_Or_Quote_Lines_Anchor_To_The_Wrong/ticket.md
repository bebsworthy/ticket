---
id: TCK-js4j

title: 'Comments on wrapped list or quote lines anchor to the wrong text (ticket documents)'

status: done
closed: 2026-11-25T09:14:40Z
status_changed: 2026-11-25T09:14:40Z

theme: web-ui

release:

created: 2026-11-25T08:32:30Z

blocks: []

related: []

parent:

rank:
---

# Description

## Problem

In a ticket's description, spec or report, text selected in a wrapped list or quote line is mapped to the wrong source span, so the comment stores and shows text the human did not select. Padded inline code and multi-line code inside a list or quote are off too.

Measured on `39ecd45` with the renderer itself. Source:

    - first line of a bullet
      second line is here
      third line too

Selecting `second line` gives `  second li`; selecting `third line too` gives `e`, a newline and `  third line`. Each wrapped line adds its indent to the error.

On this project's own texts, 115 of 446 documents (1,053 of 40,791 text leaves) have a leaf with 3 or more characters mapped to a different one.

## Cause

`alignLeaf` (`spa/src/lib/markdown/anchor.ts`) skips a continuation line's prefix only with `wrapped`, which `render.ts` passes for project documents (TCK-k59a). `parseCanonical` and `extractLeaves` (the `page` argument) need the same look.

## Wanted

- Ticket texts use the same mapping as documents; what they render as does not change.
- Decide what happens to comments that were stored with a shifted span: their stored text stays as it is, so their mark moves to what they really say. Nothing is rewritten.

## Done when

The soundness check of `tests/pageRender.test.ts` ("wrapped lines of lists and quotes", "padded and wrapped code spans") also runs for ticket texts, and an e2e selects in a wrapped bullet and reads the right quote from `ticket task <ID> comment list`.
