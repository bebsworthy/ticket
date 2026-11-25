---
id: TCK-cjwn

title: 'Ticket editor: a restored draft can silently overwrite a newer text'

status: done
closed: 2026-11-25T09:37:12Z
status_changed: 2026-11-25T09:37:12Z

theme: web-ui

release:

created: 2026-11-25T03:58:34Z

blocks: []

related: []

parent:

rank:
---

# Description

## Problem

A draft of a ticket text that was kept in localStorage does not know which revision it was made from. When it is restored after the ticket changed elsewhere, the pane takes the newest revision as its base, is not shown as stale, and a save overwrites the newer text without a warning.

Read in the code, not reproduced: `EditorPane` (`spa/src/lib/editor.svelte.ts`) stores the base revision only with `keepsBase`, which project documents set (TCK-pk5y) and ticket panes do not.

## Wanted

A restored ticket draft whose ticket text changed since is stale, as for documents, and its save is the explicit overwrite. A draft stored before this change has no base and is treated as stale if it differs.

## Also seen in the same code (decide whether they belong here)

- `Detail.svelte`: `markSaved` and the Reload and Revert paths, the native `confirm`, and an emptied draft behave differently from the document editor.
- Documents: an old draft of a deleted document opens as stale when the same path is created again.
