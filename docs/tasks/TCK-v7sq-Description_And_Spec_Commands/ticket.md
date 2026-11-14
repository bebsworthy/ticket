---
id: TCK-v7sq
was: TCK-0006

title: Description and spec commands

status: done
closed: 2026-08-24T20:58:23Z
status_changed: 2026-08-24T20:58:23Z

theme: cli

release: 1

created: 2026-08-24T18:00:00Z

blocks: []

related: []

parent:

rank:
---

# Description

Content commands for the two markdown bodies: `desc [get] / set / append` and
`spec [get] / spec set / append`, all reading bodies from stdin so shell-quoting
never fights markdown (SPEC §6). Writes recompute hashes, bump `modified_at`,
refresh revision, and (once wired) regenerate the mirror file.

## Scope

- get: raw markdown to stdout (markdown mode); JSON mode wraps `{target, hash, content}`.
- set: full replacement from stdin; `--allow-empty` to clear.
- append: adds content with a blank-line separator.
- Post-write feedback: line counts, old→new document hash, revision.

## Acceptance

- `ticket task TCK-pbqq spec set < spec.md` round-trips bytes exactly
  (after canonicalization).
- append is idempotent-safe (never glues lines together without separation).
- Empty stdin to `set` errors with the `--allow-empty` hint.
- Anchor-bearing documents keep their comments (M2) — writes here are what trigger
  re-anchoring later (TCK-tbjb hooks this path).
