---
id: TCK-9hkw

title: 'Search finds tickets and questions by id, whole or partial, in any project'

status: done
closed: 2026-11-24T14:20:19Z
status_changed: 2026-11-24T14:20:19Z

theme: search

release:

created: 2026-11-24T05:51:18Z

blocks: []

related: [TCK-1qaa, TCK-ag4w, TCK-f8z6, TCK-jvaf, TCK-kzns]

parent:

rank:
---

# Description

## Why

Agents' messages name tickets and questions by id. To open one, the human copies the id into ⌘K, and most of the time that finds nothing. With several ids in a message it is slow.

## What happens now

Typed into ⌘K on `/TCK/board` (2026-11-24, installed binary):

| Query | Result |
|---|---|
| `TCK-jvaf` | found |
| `jvaf` (no code) | no tickets match |
| `TCK-jva` (partial) | no tickets match |
| `` `TCK-jvaf` `` (pasted with backticks) | no tickets match |
| `AF-00krg` (another project) | no tickets match |
| `q-ca1cyjb` (a question) | no tickets match |
| `TCK-s19b, TCK-sc5p` (several) | no tickets match |

TCK-jvaf added only the exact, current-project form (`spa/src/lib/paletteJump.ts`). FTS does not index ids, so `/api/search` and `ticket search` never match one. The filter box on the board does match ids, but only within its own list.

## Expected in ⌘K

- A whole or partial ticket id, with or without the code: `TCK-jva`, `jva`, `jvaf`. The exact match is first; partial matches are listed, open tickets before closed.
- A whole or partial question id (`q-ca1`, `ca1cyjb`), any status. Choosing it opens `/:code/q/:qid`.
- Ids from any registered project, shown with their project. A match in the current project comes first. `/q` (no project) can search ids too.
- Pasted text is tolerated: backticks, quotes, brackets, trailing punctuation, a whole URL. Several ids in one paste list one row each.
- Legacy numbers (`TCK-0042`, `42`, `q-000045`) keep working.

## Out

Recognising ids in the clipboard, linking ids in agent messages, and similarity search (its own ticket).
