---
id: TCK-d8az

title: 'Every markdown image with alt text shows a red "not mappable" warning'

status: done
closed: 2026-11-16T23:36:49Z
status_changed: 2026-11-16T23:36:49Z

theme: web-ui

release:

created: 2026-11-16T23:32:21Z

blocks: []

related: []

parent:

rank:
---

# Description

**Seen 2026-11-17** in the asset viewer (TCK-97s7 screenshots): a markdown asset containing `![the gradient](…)` renders with a red banner, "1 rendering warning(s): image alt text is not mappable: "the gradient"".

## Cause
`spa/src/lib/markdown/leaves.ts:123` pushes a warning for every `image` node. Alt text has no tracked leaf, so a comment cannot anchor inside it. `MarkdownView.svelte:89-103` shows every warning to the reader.

This hits every surface that renders markdown with images: descriptions, specs, comments, questions, and the asset viewer. The agreed mockup screenshot linked from TCK-3q0b's description, `![Decision queue mockup](…)`, is one example. Writing alt text is good practice, yet here it is punished.

## Fix
- An image's alt text not being anchorable is expected, not a rendering problem, so it is not a reader-facing warning.
- Drop it from `warnings`. If the commenting code needs to know, expose it separately, for example as `unanchorable: number`.
- Keep real warnings visible: mermaid errors, renderer load failures.

## Tests
- vitest: a document with an image with alt text renders with no `md-warnings`.
- An existing comment-anchoring test still refuses an anchor inside alt text.
