---
id: TCK-bkn1

title: 'White background for a ticket''s document text in light mode'

status: done
closed: 2026-11-24T22:33:28Z
status_changed: 2026-11-24T22:33:28Z

theme: web-ui

release:

created: 2026-11-24T21:42:56Z

blocks: []

related: []

parent:

rank:
---

# Description

From the user (2026-11-24):

> in light mode the background of the ticket description or specification text should be white;
> currently it's transparent so the text appears on the page background color

In light mode the read view of a document has no background of its own, so its text sits on `--tk-bg` (#f7f7f5). Give it `--tk-surface` (#ffffff). The Report tab shows its text the same way, so it changes with them (not asked for, proposed for consistency).

Dark mode keeps today's look.

## Done when
- Description, Spec and Report read views are white in light mode, on the ticket page and in the drawer, on desktop and phone.
- Dark mode is unchanged (before/after screenshots).
- Comment highlights, gutters and code blocks keep their contrast on white.

## Where in the code
The read view is the bordered box around `CommentableDoc` in `spa/src/routes/Detail.svelte` (~1733). The edit preview (`.preview`) already uses `--tk-surface`; match it in light mode only. Code blocks (`CommentableDoc.svelte:746`) are painted `--tk-bg` and will show as light grey on white.
