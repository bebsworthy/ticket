---
id: TCK-2gjd

title: 'Documents: comments on project files, stored in a log, read and closed from the CLI'

status: done
closed: 2026-11-25T01:49:24Z
status_changed: 2026-11-25T01:49:24Z

theme: comments-questions

release:

created: 2026-11-24T21:40:01Z

blocks: [TCK-qg4r]

related: []

parent: TCK-z6jt

rank:
---

# Description

## What

Store comments on project documents and let the agent read and close them from the CLI. Today a comment needs a ticket (`comments.ticket` is NOT NULL, and `target` is desc, spec or report), so this is a new entity.

## Decided (2026-11-25)

- **Delivery** (q-f2n68gg): the CLI list only. No ticket is made from comments; TCK-07hr is canceled.
- **Closing** (q-agpq1za): `close <cid>` takes an optional one-line note, shown on the closed comment. No replies.

## Proposed

- **Storage:** one committed, append-only event log, `<task_dir>/_docs/comments.jsonl`, on the existing log core (`eventlog.rs`, `mirror/eventlog.rs`), with its own ops and fold, like `asset_log.rs`. It needs the union merge attribute.
- **Anchors:** path, position, quote. Re-anchored **when read**, against the file in the caller's checkout: these files change outside ticket, and an agent in a worktree has its own copy. `comments::reanchor` takes the old text, which we will not have, so it needs a variant using only the quote and the position. A read writes nothing.
- **Renamed or deleted file:** its comments list as "file missing", with the quote.
- **CLI:** `ticket doc comment list [<path>]` (open comments across all documents by default) and `close <cid>` with an optional note. Other verbs are for the spec.
- **Finding out:** agents look at tickets, so a comment on a file is on nobody's worklist. Show open document comments in `ticket changes` and in the shipped skill text. This is the only way an agent learns of them, so both matter.

## Contracts touched

CLI tree, help, goldens and `MD_FMT_VERSION`; SPEC §4 to §6 and CHANGELOG; the shipped SKILL.md; a migration if rows are cached.
