---
id: TCK-0099
title: 'Detail page UX pass — toolbar, sidebar, editor wrap, anchored comments, Q&A'
status: done
theme: web-ui
release:
created: 2026-10-22T19:21:58Z
modified: 2026-10-22T22:01:45Z
closed: 2026-10-22T22:01:45Z
status_changed: 2026-10-22T22:01:45Z
history:
- backlog@2026-10-22T19:21:58Z
- done@2026-10-22T22:01:45Z
revision: f7cd34d9ab94e0f9
blocks: []
related: [TCK-0096, TCK-0101]
parent:
---

# Description

UX/UI review findings for the ticket detail page, comments, and Q&A panel (2026-10-22 review). Grouped here; split into child tickets as they're picked up.

## Page structure
- No breadcrumb / back link, and `board` isn't highlighted in the nav. Add e.g. `KITE / doing / KITE-0003`.
- Edit and Copy brief sit BELOW the document (40 lines down on a long spec). Move them to a sticky toolbar at the top of the doc pane; add `e` to edit.
- Noise to remove: the "12 lines" counter, the `sync <hash>` disclosure (move behind a dev/details affordance), the duplicate Edit button in the empty-description state.
- "show removed" checkbox is ambiguous — fold it into a comments filter ("show resolved/removed").

## Sidebar
- Section headings are inconsistent: `assets` is larger/bolder with a filled gray `+ add`; `links` has an outlined `+ add`. One section-header component.
- The `similar` empty state shows a CLI command — not actionable in the web UI. Show a muted "no similar tickets" or hide the section.
- The `blocked by TCK-0078` chain line repeats the chip; render it only when the chain is transitive (length > 1).
- The sidebar scrolls away on long specs — make it sticky.

## Editor
- The source textarea doesn't soft-wrap, so long lines are cut off. Wrap by default; consider scroll sync with the preview.

## Anchored comments
- The 💬 marker (`sup.cmt-marker`) overlaps the following glyph.
- Selections may start/end mid-word (a comment anchored to "not" inside "notes"). Snap selections to word boundaries.
- Marker tooltip reads `comment c-000002 L4-C8→L4-C11` — dev-speak; show the comment's first line instead.
- The selection "Comment" button is light-styled in dark mode.
- The popover has both `close` (resolves the thread) and ✕ (dismisses the popover). Rename the former "Resolve"; show the author.
- No list of all threads anywhere — add a "Comments (n)" tab beside Questions.

## Questions panel
- Inline code isn't rendered in question text (`open` shows its backticks).
- One-click approve per suggestion row instead of radio + Approve.
- Heading `questions · tck-0091` lowercases the id.
