---
id: TCK-tgxb

title: 'Documents: serve a git-ignored file that a document links to'

status: done
closed: 2026-11-25T19:06:09Z
status_changed: 2026-11-25T19:06:09Z

theme: web-ui

release:

created: 2026-11-25T11:33:29Z

blocks: []

related: [TCK-k59a, TCK-vrm8]

parent:

rank:
---

# Description

## What

The document routes serve only what git sees. Let them also serve a git-ignored file when a document in the project links to it, so that a document can show or open local files that are deliberately kept out of git.

## Why

Reports often sit beside large files that should not be committed. Seen on 2026-11-25 in `research-review/`: the reports show 496 screenshots (145 MB) that `.gitignore` leaves out. Every image is broken in the Docs view and the raw route answers 404. The only way to see them there is to un-ignore them, and then any `git add -A` can commit them. Six were un-ignored by hand for the synthesis; the other reports still show broken images.

## Today

The path rule (SPEC §7 "What can be read" and "Documents"; `crates/ticket/src/docs.rs`, rule 4) requires that `git ls-files -co --exclude-standard` lists the path. Anything else gets one identical 404, so nobody learns whether an ignored file exists.

## Constraints

- **Decided (q-pfew4p4, told in chat 2026-11-25): any linked file is served**, whatever its type. Accepted risk, to be stated in SPEC §7 "What can be read": the same web UI can edit and create documents (TCK-pk5y, TCK-xrwq), so whoever passes the request boundary (with `allowed_hosts`, everyone the tunnel lets in) can write `[x](.env)` and then read it.
- The rest of the path rule stays: inside the root, no `..`, nothing in `.ticket/`, `.git` or the task dir; a symlink's target is held to the same rules.
- Reading only. An ignored file does not become listed, editable, creatable or commentable.
- An ignored file that no document links to still gets today's 404, also when it exists.
- Checking for the link must not make each image request scan every document.

## Done when

- The images of `research-review/reports/*.md` show in the Docs view with `research-review/screenshots/` ignored.
- Tests: linked and ignored is served; ignored and not linked gets the same 404 as a missing file; `.ticket/`, `.git`, the task dir and a path or symlink out of the root stay refused when linked.
- SPEC §7 (with the accepted risk) and its version, CHANGELOG and the `docs.rs` path rule are updated.
