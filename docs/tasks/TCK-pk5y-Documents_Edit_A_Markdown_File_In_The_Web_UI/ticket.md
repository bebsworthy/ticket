---
id: TCK-pk5y

title: 'Documents: edit a markdown file in the web UI'

status: done
closed: 2026-11-25T03:14:15Z
status_changed: 2026-11-25T03:14:15Z

theme: web-ui

release:

created: 2026-11-24T21:40:02Z

blocks: [TCK-xrwq]

related: [TCK-se8x, TCK-vrm8]

parent: TCK-z6jt

rank:
---

# Description

## What

Edit a markdown document in the web UI and save it to the working tree.

## Proposed

- **Saving:** the client sends the hash of the bytes it loaded; a file changed since is refused and the editor's existing stale flow takes over (`lib/editor.svelte.ts`). Atomic write (temp file and rename), keeping the file's mode. No git commit.
- **Bytes:** keep the file's CRLF and BOM, and its missing final newline. `canonicalize_document` strips the first two and forces the newline, which would make diff noise.
- **Limits:** `.md` files of the document list only; never the task dir, `.ticket/` or `.git/`; no symlinks out of the project. No rename or delete in v1.

## Agent instruction files

Decided (q-j4a3spb, 2026-11-25): `CLAUDE.md`, `AGENTS.md` and `.claude/skills/**` are edited and created like any other document, with no special case.

The accepted risk: agents follow these files, and `serve` has no auth and may be reachable through a tunnel (TCK-vrm8), so whoever reaches it can change what the agents do. Say so in SPEC §7 "Request boundary" and next to `allowed_hosts` in the docs.
