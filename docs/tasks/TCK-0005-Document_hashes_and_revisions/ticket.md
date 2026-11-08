---
id: TCK-0005
title: Document hashes and revisions
status: done
theme: storage
release: 1
created: 2026-08-24T18:00:00Z
modified: 2026-08-24T20:38:16Z
closed: 2026-08-24T20:38:16Z
status_changed: 2026-08-24T20:38:16Z
history:
- todo@2026-08-24T18:00:00Z
- done@2026-08-24T20:38:16Z
revision: b0f6dee4b4b318de
blocks: [TCK-0010, TCK-0013]
related: [TCK-0014]
parent:
---

# Description

The hashing scheme everything else leans on: `desc_hash` / `spec_hash` (per-document
content hashes that comment anchors reference) and the composite `revision`
(SPEC §4.1). Comment/question additions must change `revision` but not the document
hashes — that distinction is the whole point and is encoded in what feeds the hash.

## Scope

- Canonicalization rules (newline policy) before hashing.
- `desc_hash`/`spec_hash`: sha256 of canonical document bytes, truncated hex.
- `revision`: sha256 over document hashes + the metadata fields that define the
  ticket's identity/state.
- Hash recomputation wired into every write path via a single helper.

## Acceptance

- Same content → same hash across platforms (newline canonicalization tested).
- Comment/question/link/theme-name changes never change document hashes.
- Any of {description, spec, title, status, theme, release, closed_at} changes →
  new revision.
- Hash helper is the only place sha2 is invoked for ticket content.
