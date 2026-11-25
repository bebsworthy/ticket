---
id: TCK-k59a

title: 'Documents: browse the project''s markdown, with relative links that resolve'

status: done
closed: 2026-11-25T01:12:58Z
status_changed: 2026-11-25T01:12:58Z

theme: web-ui

release:

created: 2026-11-24T21:40:01Z

blocks: [TCK-pk5y, TCK-qg4r]

related: [TCK-tcvx]

parent: TCK-z6jt

rank:
---

# Description

## What

A documents view in the web UI: a tree of the project's markdown files, each rendered, with links that work.

## Which files

Decided (q-settjk2): every `.md` that git sees, tracked or untracked but not ignored (`git ls-files -co --exclude-standard`), minus the task dir, minus a configurable exclude list. Without git, the page says there is nothing to show (spec §1).

Markdown files outside the task dir, 2026-11-24: 171 in this repository, 77 to 175 in six other local projects. A plain walk here (skipping `target/` and `node_modules/`) finds about 2,580, mostly cloned repos under `research/` and agent worktrees. Git's list still has noise: 69 files under `crates/ticket`, 22 fuzz seeds.

## Links

- Only markdown is in the tree. A link may open **any git-visible file**, read-only, so no graph of referenced files is computed. Projects link a lot to `.rs`, `.kt`, `.ts`, `.json` and images.
- An ignored file (`.env`) is never served, even when a document links to it. Paths and symlinks must resolve inside the project.
- A link into the task dir opens the ticket page. A link to a directory, `#section` and a missing target need a defined behaviour.
- Files are served with the asset route's per-kind headers (`ASSET_CSP_*` in `server/api.rs`) and shown with the asset viewer.

## Renderer gaps (`spa/src/lib/markdown/render.ts`)

- Relative links are not resolved; only `assets/<name>` is.
- Links always open a new tab.
- Headings have no ids, so `#section` goes nowhere.
- Raw HTML shows as source, which is common in READMEs.
- Front matter: I saw no handling; to check.

## Also

- Find a document by path or title in the palette. Full-text search is out of scope.
- The open document refreshes when its file changes on disk; today's watcher does not cover these files.
- The checkout served is the main one, also when agents work in worktrees.


## Mockup

[Docs pages mockup — agreed 2026-11-25](assets/docs-pages.html): the sidebar entry, a document, a folder, a non-markdown file, filter and palette, states, phone.
