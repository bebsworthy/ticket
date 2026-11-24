---
id: TCK-0acv

title: 'Edit part of a description or spec: exact-match replace blocks'

status: done
closed: 2026-11-24T13:57:45Z
status_changed: 2026-11-24T13:57:45Z

theme: cli

release:

created: 2026-11-24T05:20:33Z

blocks: []

related: [TCK-1re7]

parent:

rank:
---

# Description

## Problem

The CLI can replace a whole description or spec (`set`) or add to its end (`append`), but not change part of it. To fix one line, an agent sends the whole document again, or scripts get, patch, set.

Measured on this repo's agent session logs, 2026-11-24 (approximate, matched on command text):

| What agents did | Commands |
| --- | --- |
| `desc`/`spec set` | 174 |
| of which: whole document sent, new tickets included | ~115 |
| of which: `get`, patch with Python or `sed`, `set` | at least 15 |
| `append` | 30 |

- **Cost:** a full rewrite spends tokens on unchanged text and can change it by accident.
- **Lost updates:** CLI `set` is last-write-wins; `expect_revision` exists only on `update` and the API.
- Several agent scripts did the same thing by hand: `assert s.count(old) == 1`, then replace.

## Proposal

`task <ID> desc patch` and `task <ID> spec patch` read search/replace blocks, or a unified diff, on stdin (verb decided by the human, 2026-11-24, q-q1dqrwf):

```
ticket task <ID> spec patch <<'EOS'
<<<<<<< SEARCH
**Open:** who owns the server process.
=======
**Server:** a per-user launchd agent.
>>>>>>> REPLACE
EOS
```

- **Exactly once:** each SEARCH must match exactly one place, byte for byte. Zero or several matches exit 1, and the error names the block and the count.
- **All or nothing:** several blocks apply in order, in one transaction. One failure writes nothing.
- **Deletion:** an empty REPLACE deletes the text. An empty SEARCH is an error.
- **Stale text:** if the passage changed since it was read, the block no longer matches and the edit is refused.
- **Unified diffs are accepted too** (decided by the human, 2026-11-24, q-cz2s1ca). Line numbers are ignored: each hunk becomes a block (context + `-` lines = SEARCH, context + `+` lines = REPLACE) under the same rules. A hunk with no context or deleted line is refused, as is a diff naming two files.
- **Telling them apart:** the first line (`<<<<<<< SEARCH` against `---`, `diff --git` or `@@`). Anything else, an `apply_patch` envelope included, is refused with an error that shows the block form.
- **Docs:** help and the skill teach blocks.
- **Same pipeline as `set`:** canonicalization, comment re-anchoring, the asset hint, the empty-document guard, actor, mirror write.

## To settle in the spec

- A document that itself contains the marker lines.
- Diff details: a missing space on an empty context line, `\ No newline at end of file`, and deleted lines that look like a `---` header.
- Matching against the stored text, and whether SEARCH covers whole lines or may be part of a line.
- Whether the HTTP API gets the same operation (CLI/API parity).

## Surfaces

SPEC §6, CLI tree, help and goldens (`MD_FMT_VERSION`), SKILL.md (rule 8 and the command list), CHANGELOG.

## Out

- **A `ticket sed` dialect:** line-based, escaping-heavy for prose, differs between macOS and GNU, exits 0 on no match. `spec get | sed … | spec set` already works.
- **`ticket grep` / `find`:** agents already run the real tools on the mirror (~108 greps against ~12 `ticket search`).
- **Direct mirror edits by agents:** they can conflict and are not recorded through a command. Rule 8 stays.
