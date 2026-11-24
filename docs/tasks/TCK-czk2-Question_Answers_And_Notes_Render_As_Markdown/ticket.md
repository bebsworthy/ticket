---
id: TCK-czk2

title: Question answers and notes render as markdown

status: done
closed: 2026-11-24T02:56:16Z
status_changed: 2026-11-24T02:56:16Z

theme: web-ui

release:

created: 2026-11-24T02:33:04Z

blocks: []

related: []

parent:

rank:
---

# Description

## Problem

TCK-xfx1 gave the question text box (`DecisionPanel.svelte`, `q-box-text`: the answer, the note on a choice and the clarify note) an asset picker, paste and drop. The texts written there are still shown as plain text, so an inserted `![shot](assets/shot.png)` reads as markdown source once it is sent. TCK-xfx1's As built section names the gap.

## Scope

- Free answers, notes on a choice and clarify notes render through `MarkdownView` with `assetUrls`, `assets` and `onOpenAsset`, as the question context does, everywhere they are shown: `QuestionOutcome.svelte`, `DecisionPanel.svelte` (ticket tab, question page, inbox, `/q`), the ticket tab's answer block and the inbox's Waiting on agent rows.
- Compact one-line rows stay inline: chips, never cards.
- A plain answer keeps its look, line breaks included.
- The inbox and the question page also fetch a ticket's asset list when only an answer or a note mentions `assets/`.

## Out

- The CLI's and `questions.md`'s output (already markdown).
- Links on ticket ids in these texts.

## Acceptance criteria

1. An asset inserted through the box shows as the embed on every surface above, and opens the viewer there.
2. Line breaks, blank lines and literal HTML in a plain answer read as before.
3. `SPEC` §7 says so; vitest and Playwright cover it; light and dark checked.
